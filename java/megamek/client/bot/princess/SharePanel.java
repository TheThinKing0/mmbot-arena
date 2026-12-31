// SPDX-License-Identifier: GPL-3.0-or-later
package megamek.client.bot.princess;

import com.fasterxml.jackson.databind.JsonNode;
import com.fasterxml.jackson.databind.node.ObjectNode;
import java.awt.*;
import java.awt.event.*;
import java.io.IOException;
import java.nio.file.*;
import java.util.*;
import java.util.List;
import java.util.concurrent.*;
import javax.swing.*;
import megamek.client.ui.Messages;
import megamek.client.ui.clientGUI.ClientGUI;
import megamek.client.ui.clientGUI.boardview.BoardView;
import megamek.common.event.GameEndEvent;
import megamek.common.event.GameListenerAdapter;
import megamek.common.event.PostGameResolution;
import megamek.common.game.Game;
import megamek.common.units.Entity;
import megamek.common.units.Mek;

/** The Game Log window: recording, notes and review. */
public final class SharePanel extends JPanel {
    static final KeyStroke TOGGLE = KeyStroke.getKeyStroke(KeyEvent.VK_L,
            InputEvent.CTRL_DOWN_MASK | InputEvent.SHIFT_DOWN_MASK);
    static final String[] KINDS = {"interesting", "bot_mistake", "disagree"};
    static final String[] LABELS = {"Interesting", "Bot mistake", "Disagree"};
    final List<JsonNode> frames = new ArrayList<>();
    final List<Integer> flagged = new ArrayList<>();
    final List<String> notes = new ArrayList<>();
    Path root;
    final ExecutorService disk = Executors.newSingleThreadExecutor(r -> {
        Thread t = new Thread(r, "Local position log");
        t.setDaemon(true);
        return t;
    });
    final JLabel status = new JLabel("Recording off"), progress = new JLabel("Waiting for play");
    final JLabel phase = new JLabel("No positions yet"), details = new JLabel(" ");
    final JPanel body = new JPanel();
    final JPanel annotations = block("Flag this position");
    final JTextArea note = new JTextArea(3, 26);
    final JComboBox<String> units = new JComboBox<>();
    final JButton decline = new JButton("Do not record this match");
    final JButton prev = new JButton("Back"), next = new JButton("Next"), latest = new JButton("Latest");
    final JButton flag = new JButton("Add flag"), review = new JButton("Flags (0)");
    final JComboBox<String> category = new JComboBox<>(LABELS);
    final JSlider slider = new JSlider(0, 0, 0);
    final Runnable hide;
    final Object queueLock = new Object();
    private static final Set<Path> RECOVERED_ROOTS = new HashSet<>();
    boolean terminalQueued;
    private volatile boolean discarded;
    Thread shutdownHook;
    volatile boolean active, failed, sessionWritten;
    boolean ended, changing, syncingSettings;
    /** Rows from before the first recorded position. Dropped if this game cannot be recorded. */
    private final List<ObjectNode> waiting = new ArrayList<>();
    long decisionCursor;
    private long sequence;
    private final Set<Integer> recordedBots = new HashSet<>();
    GameLogSettings settings = GameLogSettings.load();
    final JCheckBox prefSaveLogs = new JCheckBox("Record my games");
    final JCheckBox prefAutoUpload = new JCheckBox("Submit logs to server");
    final JButton resetAnonId = new JButton("New ID");
    final JButton copyId = new JButton("Copy ID");
    final JButton chooseFolder = new JButton("Choose Game Log folder\u2026");
    final JTextField idField = new JTextField(28), folderField = new JTextField(28);
    /** Called when the player changes "Record my games". */
    Runnable recordChoice = () -> {};
    /** The random ID in this recording, also after the player chose a new one. */
    volatile String logId; // Existing anonymous player ID used by the uploader.
    final UUID recordingId = UUID.randomUUID();
    private boolean hasEnd, hostedLog, openingHeld;
    // Consent belongs to this recording. This window can still withdraw it.
    private volatile boolean submit;
    Path dir;
    int index = -1;
    Runnable started = () -> {};
    Runnable highlight = () -> {};
    final JCheckBox mark = new JCheckBox("Highlight selected unit", false);
    /** Who was ahead after each round of this recording, if the player asked for the page. */
    final GameGraph graph = new GameGraph();

    SharePanel(Path root, Runnable hide) {
        super(new BorderLayout(0, 8));
        this.root = root;
        this.hide = hide;
        setBorder(BorderFactory.createEmptyBorder(10, 12, 10, 12));
        status.setFont(status.getFont().deriveFont(Font.BOLD));
        add(row(status), BorderLayout.NORTH);
        add(body);
        JButton close = new JButton("Hide");
        close.setToolTipText("Note: hiding the panel will continue recording.");
        close.addActionListener(e -> hide.run());
        JPanel southBox = new JPanel();
        southBox.setLayout(new BoxLayout(southBox, BoxLayout.Y_AXIS));
        JPanel prefRow = new JPanel(new FlowLayout(FlowLayout.LEFT, 6, 0));
        prefAutoUpload.setToolTipText("Sends logs to logs.nubattlevalue.com when recording ends. Logs too large to send stay on your computer.");
        resetAnonId.setToolTipText("<html>Generate a new ID for future games. Your old IDs are listed in " + GameLogSettings.OLD_IDS
            + " in the log folder<br>on this computer, you need those if you want all old game data deleted.</html>");
        prefRow.add(prefSaveLogs);
        prefRow.add(prefAutoUpload);
        southBox.add(prefRow);
        southBox.add(GameGraph.controls());
        idField.setEditable(false);
        idField.setToolTipText("<html>Your logs will be identified with this ID. To have sent logs permanently deleted,<br>"
            + "write to nubattlevalue@gmail.com with this ID.</html>");
        southBox.add(row(new JLabel("Your random ID"), copyId, resetAnonId));
        southBox.add(row(idField));
        folderField.setEditable(false);
        southBox.add(row(new JLabel("Logs are saved in")));
        chooseFolder.setToolTipText("Previous IDs remain in the default Game Log folder.");
        chooseFolder.addActionListener(e -> chooseFolder());
        southBox.add(row(folderField));
        southBox.add(row(chooseFolder));
        if (!Boolean.getBoolean("megamek.gamelog.offline") && !Boolean.getBoolean("inspector.offline")) {
            southBox.add(row(new JLabel("Ctrl+Shift+L   •   Show / hide"), close));
        } else {
            southBox.add(row(new JLabel(""), close));
        }
        add(southBox, BorderLayout.SOUTH);
        wireSettingsControls();
        body.setVisible(false);
        body.setLayout(new BoxLayout(body, BoxLayout.Y_AXIS));

        decline.addActionListener(e -> declineMatch());
        earlierPart(false);
        body.add(row(decline));
        body.add(Box.createVerticalStrut(6));
        JPanel timeline = block("Positions");
        timeline.add(row(phase, progress));
        timeline.add(row(slider));
        JPanel nav=new JPanel(new GridLayout(1,4,4,0));
        for (var b:List.of(prev,next,latest,review)) nav.add(b);
        timeline.add(row(nav));
        timeline.add(Box.createVerticalStrut(5));
        units.setPrototypeDisplayValue("Friendly   Phoenix Hawk PXH-1 #2   •   0706");
        timeline.add(row(units));
        timeline.add(row(details));
        timeline.add(row(mark));
        body.add(timeline);
        note.setLineWrap(true);
        note.setWrapStyleWord(true);
        note.putClientProperty("JTextField.placeholderText", "Optional note");
        annotations.add(row(new JLabel("Optional note")));
        annotations.add(new JScrollPane(note));
        annotations.add(Box.createVerticalStrut(5));
        annotations.add(row(category, flag));
        body.add(annotations);
        prev.addActionListener(e -> select(index - 1));
        next.addActionListener(e -> select(index + 1));
        latest.addActionListener(e -> select(frames.size() - 1));
        slider.addChangeListener(e -> { if (!changing) select(slider.getValue()); });
        units.addActionListener(e -> { if (!changing) describe(); });
        mark.addActionListener(e -> highlight.run());
        flag.addActionListener(e -> addFlag());
        review.addActionListener(e -> {
            JPopupMenu menu = new JPopupMenu();
            for (int i=0; i<flagged.size(); i++) {
                int n = flagged.get(i);
                int entry = i;
                menu.add("Position " + (n+1) + "   •   " + labels.get(i)).addActionListener(x -> {
                    select(n);
                    units.setSelectedIndex(actors.get(entry));
                    if (!notes.get(entry).isBlank()) {
                        JTextArea saved = new JTextArea(notes.get(entry), 5, 30);
                        saved.setLineWrap(true); saved.setWrapStyleWord(true); saved.setEditable(false);
                        JOptionPane.showMessageDialog(this, new JScrollPane(saved), "Saved note", JOptionPane.PLAIN_MESSAGE);
                    }
                });
            }
            menu.show(review, 0, review.getHeight());
        });
        refresh();
    }
    final List<String> labels = new ArrayList<>();
    final List<Integer> actors = new ArrayList<>();

    static JPanel row(JComponent... parts) {
        JPanel bar = new JPanel(new BorderLayout(6, 0));
        bar.add(parts[0]);
        if (parts.length > 1) {
            JPanel right = new JPanel(new FlowLayout(FlowLayout.TRAILING, 3, 0));
            for (int i=1; i<parts.length; i++) right.add(parts[i]);
            bar.add(right, BorderLayout.EAST);
        }
        bar.setMaximumSize(new Dimension(Integer.MAX_VALUE, Math.max(26,bar.getPreferredSize().height)));
        return bar;
    }
    static JPanel block(String title) {
        JPanel p = new JPanel();
        p.setBorder(BorderFactory.createTitledBorder(title));
        p.setLayout(new BoxLayout(p, BoxLayout.Y_AXIS));
        return p;
    }
    void start() {
        if (dir != null || ended) return;
        synchronized (queueLock) {
            submit = prefAutoUpload.isSelected();
            dir = root.resolve("sessions").resolve(UUID.randomUUID().toString());
            shutdownHook = new Thread(this::drainOnShutdown, "Save local position log");
            Runtime.getRuntime().addShutdownHook(shutdownHook);
            write(() -> SessionExport.optIn(dir, true, true, recordingId));
        }
        decisionCursor = BotDecisionLog.latestSeq();
        graph.start();
        active = true;
        chooseFolder.setEnabled(false);
        status.setText("Recording locally");
        body.setVisible(true);
        Window w = SwingUtilities.getWindowAncestor(this);
        if (w != null) {
            w.pack();
            Rectangle b=w.getGraphicsConfiguration().getBounds();
            w.setLocation(Math.max(b.x,Math.min(w.getX(),b.x+b.width-w.getWidth())),
                    Math.max(b.y,Math.min(w.getY(),b.y+b.height-w.getHeight())));
        }
        refresh(); started.run();
    }
    /** The status line of the last recording that ended by itself; it still changes while that log is sent. */
    private static JLabel lastEnded;
    /** Closes the window when a recording has ended. */
    Runnable over = () -> {};
    /** Shows how the last recording ended, until this panel records. */
    void showLast() {
        JLabel last = lastEnded;
        if (last == null) {
            // Only the newest export counts: an old failure is no news.
            try (var files = Files.list(root.resolve("exports"))) {
                var newest = files.filter(f -> f.toString().endsWith(".zip"))
                      .max(java.util.Comparator.comparingLong(f -> f.toFile().lastModified())).orElse(null);
                if (newest != null && Files.exists(newest.resolveSibling(newest.getFileName() + ".unconfirmed")))
                    status.setText("Saved, but not sent");
            } catch (IOException | RuntimeException unavailable) { /* No earlier exports. */ }
            return;
        }
        Runnable show = () -> {
            if (dir != null || ended || last != lastEnded) return;
            String text = last.getText();
            status.setText("Last game: " + (text.startsWith("ZIP") ? text : text.substring(0, 1).toLowerCase(Locale.ROOT) + text.substring(1)));
            status.setToolTipText(last.getToolTipText());
        };
        show.run();
        last.addPropertyChangeListener("text", e -> show.run());
    }
    /** Shows one line of text after a recording that ended by itself. */
    java.util.function.Consumer<String> notice = text -> {};
    private boolean told;
    void tell(String text) {
        if (!ended || told) return;
        told = true;
        notice.accept(text);
    }
    void finish(String message) {
        end(message, false);
    }
    void recordingFailed() {
        if (!active) return;
        failed = true;
        submit = false;
        try {
            finish("Write failed");
            tell("Game log could not be saved.");
        } catch (Throwable ignored) {
            // A broken display must not throw again while closing the recording.
        }
    }
    void guarded(Runnable action) {
        try {
            action.run();
        } catch (Throwable failure) {
            recordingFailed();
        }
    }
    void end(String message, boolean revoked) {
        if (!active) return;
        synchronized (queueLock) {
            if (!revoked && !failed && !hasEnd && !frames.isEmpty()) {
                var last = frames.getLast();
                event(GameLogCapture.JSON.createObjectNode().put("type", hostedLog ? "end" : "gap").put("finished", false).put("gapV1", "interrupted")
                      .put("round", last.path("round").asInt()).put("phase", last.path("phase").asText())
                      .put("turn", last.path("turn").asInt()));
            }
            active = false;
            ended = true;
            discarded = told = revoked;
            if (revoked) submit = false;
            waiting.clear();
            queueTerminal(revoked);
        }
        stopped.run();
        if (revoked) {
            index = -1;
            frames.clear();
            notes.clear();
            labels.clear();
            actors.clear();
            flagged.clear();
            designs.clear();
            displayed.clear();
            counts.clear();
            number.clear();
            declined.run();
        }
        if (revoked) graph.discard();
        status.setText(message);
        if (!revoked) lastEnded = status;
        refresh();
        highlight.run();
        if (!revoked) over.run();
    }
    void recover() {
        Path key = root.toAbsolutePath().normalize();
        synchronized (RECOVERED_ROOTS) {
            if (RECOVERED_ROOTS.add(key)) disk.execute(() -> {
                try {
                    SessionExport.recover(key.resolve("sessions"), key.resolve("exports"));
                } catch (IOException | RuntimeException ex) {
                    SwingUtilities.invokeLater(() -> {
                        if (!active && dir == null) status.setToolTipText("Could not recover an earlier local ZIP");
                    });
                }
            });
        }
    }
    void queueTerminal(boolean revoked) {
        synchronized (queueLock) {
            if (terminalQueued || dir == null) return;
            terminalQueued = true;
            disk.execute(() -> {
                try {
                    if (revoked) SessionExport.discard(dir);
                    else if (!writeFailed) {
                        Path zip = SessionExport.finish(dir, root.resolve("exports"));
                        if (zip == null) SwingUtilities.invokeLater(() -> {
                            status.setText("This match is not recorded");
                            tell("This match is not recorded");
                        });
                        else graph.finish(zip);
                        if (zip != null && submit && logId != null) {
                            uploadAsync(zip, logId);
                        } else if (zip != null) SwingUtilities.invokeLater(() -> {
                            status.setText("ZIP saved on this computer");
                            status.setToolTipText(zip.toString());
                            tell("Game log saved locally.");
                        });
                    }
                } catch (IOException | RuntimeException ex) {
                    SwingUtilities.invokeLater(() -> {
                        status.setText(revoked
                                ? "Stopped, but the files of this match could not all be deleted" : "ZIP save failed • local samples kept");
                        tell("Game log could not be saved.");
                    });
                }
            });
        }
    }
    void close(String message) {
        end(message, false);
        synchronized (queueLock) {
            if (disk.isShutdown()) return;
            if (shutdownHook != null) disk.execute(() -> {
                try { Runtime.getRuntime().removeShutdownHook(shutdownHook); }
                catch (IllegalStateException ignored) { /* The worker is shutting down. */ }
            });
            disk.shutdown();
        }
    }
    void drainOnShutdown() {
        synchronized (queueLock) {
            queueTerminal(false);
            disk.shutdown();
        }
        try { disk.awaitTermination(Long.MAX_VALUE, TimeUnit.NANOSECONDS); }
        catch (InterruptedException ex) { Thread.currentThread().interrupt(); }
    }
    interface Write { void run() throws IOException; }
    void write(Write action) {
        synchronized (queueLock) {
            if (terminalQueued) return;
            disk.execute(() -> {
                if (discarded || writeFailed) return;
                try { action.run(); }
                catch (Throwable ex) {
                    writeFailed = true;
                    SwingUtilities.invokeLater(() -> {
                        failed = true;
                        finish("Write failed");
                        status.setText("Write failed • check disk");
                        refresh();
                        tell("Game log could not be saved.");
                    });
                }
            });
        }
    }
    boolean writeFailed; // used only by the file worker
    void wireSettingsControls() {
        syncSettingsUi();
        prefSaveLogs.addActionListener(e -> {
            if (syncingSettings) return;
            boolean saveOn = prefSaveLogs.isSelected();
            boolean uploadOn = saveOn && prefAutoUpload.isSelected();
            if (persistSettings(true, saveOn, uploadOn)) recordChoice.run();
        });
        prefAutoUpload.addActionListener(e -> {
            if (syncingSettings) return;
            boolean uploadOn = prefAutoUpload.isSelected();
            boolean saveOn = uploadOn || prefSaveLogs.isSelected();
            if (persistSettings(true, saveOn, uploadOn)) recordChoice.run();
        });
        resetAnonId.addActionListener(e -> {
            try {
                var fresh = GameLogSettings.regenerateId();
                settings = fresh;
                syncSettingsUi();
            } catch (IOException | RuntimeException ex) {
                status.setText("Could not change the ID");
            }
        });
        copyId.addActionListener(e -> {
            try {
                copyId(Toolkit.getDefaultToolkit().getSystemClipboard());
            } catch (IllegalStateException | HeadlessException busy) {
                status.setText("Could not copy the ID. Select it and press Ctrl+C.");
            }
        });
    }
    void copyId(java.awt.datatransfer.Clipboard target) {
        target.setContents(new java.awt.datatransfer.StringSelection(idField.getText()), null);
    }
    void syncSettingsUi() {
        syncingSettings = true;
        try {
            prefSaveLogs.setSelected(settings.saveLogs());
            prefAutoUpload.setSelected(settings.autoUpload());
            idField.setText(settings.anonPlayerId());
            idField.setCaretPosition(0);
            folderField.setText(root.toString());
            folderField.setCaretPosition(0);
        } finally {
            syncingSettings = false;
        }
    }
    private void chooseFolder() {
        if (dir != null || ended) return;
        JFileChooser picker = new JFileChooser(root.toFile());
        picker.setFileSelectionMode(JFileChooser.DIRECTORIES_ONLY);
        if (picker.showOpenDialog(this) != JFileChooser.APPROVE_OPTION) return;
        try {
            settings = GameLogSettings.saveOutput(picker.getSelectedFile().toPath());
            root = settings.outputPath(root);
            syncSettingsUi();
            recover();
        } catch (IOException | RuntimeException ex) {
            status.setText("Could not save your choice. The old setting still applies.");
        }
    }
    boolean persistSettings(boolean prompted, boolean saveOn, boolean uploadOn) {
        try {
            settings = GameLogSettings.save(prompted, saveOn, uploadOn, settings.anonPlayerId());
            if (active && !uploadOn) submit = false;
            return true;
        } catch (IOException | RuntimeException ex) {
            status.setText("Could not save your choice. The old setting still applies.");
            return false;
        } finally {
            syncSettingsUi();
        }
    }
    Runnable stopped = () -> {};
    Runnable declined = () -> {};
    /** Ends this recording and deletes what it wrote. The settings stay as they are. */
    private boolean earlier;
    void earlierPart(boolean saved) {
        earlier = saved;
        decline.setToolTipText("Immediately stop recording, " + (saved ? "nothing more" : "nothing") + " will be saved or submitted from this game.");
    }
    void declineMatch() {
        if (!active) return;
        end(earlier ? "The rest of this match is not recorded" : "This match is not recorded", true);
        units.removeAllItems();
        note.setText("");
        details.setText("");
        body.setVisible(false);
        Window w = SwingUtilities.getWindowAncestor(this);
        if (w != null) w.pack();
    }
    void uploadAsync(Path zip, String anonId) {
        SwingUtilities.invokeLater(() -> {
            status.setText("Saved. Sending…");
            status.setToolTipText(zip.toString());
        });
        Path marker = zip.resolveSibling(zip.getFileName() + ".unconfirmed");
        try { Files.createFile(marker); }
        catch (IOException | RuntimeException unavailable) { /* Still try the approved submission. */ }
        Thread worker = new Thread(() -> {
            boolean ok = false;
            boolean large = false;
            String detail = "upload unavailable";
            try {
                large = GameLogUploader.tooLarge(zip);
                if (large) {
                    if (Files.size(zip) > GameLogUploader.MAX_UPLOAD_BYTES)
                        detail = "over the " + GameLogUploader.MAX_UPLOAD_BYTES / 1024 + " KB limit";
                    else detail = "Game log exceeds the 5 MB raw size limit.";
                } else {
                    GameLogUploader.UploadResult result = GameLogUploader.upload(zip, anonId);
                    ok = result.ok();
                    large = result.statusCode() == 413;
                    detail = result.message();
                }
            } catch (Exception ex) {
                if (ex instanceof InterruptedException) {
                    Thread.currentThread().interrupt();
                }
                detail = "upload unavailable";
            }
            if (ok || large) {
                try { Files.deleteIfExists(marker); }
                catch (IOException | RuntimeException ignored) { /* Keep the conservative status. */ }
            }
            boolean finalOk = ok;
            boolean tooLarge = large;
            String finalDetail = detail;
            SwingUtilities.invokeLater(() -> {
                status.setText(finalOk ? "Saved and sent"
                        : tooLarge ? "Saved, but too large to send" : "Saved, but not sent");
                status.setToolTipText(finalOk ? zip.toString() : (zip + " (" + finalDetail + "). It will not be sent again automatically."));
                tell(finalOk ? "Game log saved locally and sent to the server."
                        : "Game log saved locally, but it could not be sent.");
            });
        }, "Game Log uploader");
        worker.setDaemon(true);
        worker.start();
        // This runs on the disk queue. Its shutdown hook stays registered until this task returns.
        if (!SwingUtilities.isEventDispatchThread()) awaitUpload(worker, 18000);
    }

    static void awaitUpload(Thread worker, long millis) {
        try { worker.join(millis); }
        catch (InterruptedException ex) { Thread.currentThread().interrupt(); }
        if (worker.isAlive()) worker.interrupt();
    }
    void beginSession(Game game, int side, Map<String, ?> bots, int player, ObjectNode frame, boolean opening) {
        if (!active || failed || sessionWritten) return;
        var session = GameLogCapture.buildSession(game, side, bots, player, settings.anonPlayerId(), opening);
        var origin = GameLogOrigin.of(game);
        if (origin != null) {
            session.put("logId", recordingId.toString());
            hostedLog = true;
            if (opening) origin.describe(game, session, frame);
        }
        if (opening && origin != null && origin.defer(game)) {
            var seat = game.getPlayer(player);
            var graphFrame = seat == null ? null : graph.prepare(game, seat, frame);
            openingHeld = true;
            BlindFire.after(game, () -> guarded(() -> {
                openingHeld = false;
                if (!active || failed || sessionWritten) return;
                writeSession(session);
                origin.recorded(game, this, frame);
                accept(frame);
                if (active) graph.accept(graphFrame);
            }));
            return;
        }
        writeSession(session);
        if (origin != null) origin.recorded(game, this, frame);
    }

    void writeSession(ObjectNode session) {
        if (!active || failed || sessionWritten) return;
        logId = session.path("anonPlayerId").asText(null);
        session.path("bots").forEach(b -> recordedBots.add(b.path("player").asInt()));
        write(() -> {
            Files.createDirectories(dir);
            GameLogCapture.append(dir.resolve("session.json"), session);
        });
        synchronized (queueLock) {
            sessionWritten = true;
            waiting.forEach(this::writeEvent);
            waiting.clear();
        }
    }
    /** The initiative frame may precede the local bot's first player packet. Only the bot's own
     * matching client can supply a missing build. No attendance events or private state are copied. */
    void botBuilds(Game game, GameLogCapture.Seats seats, Map<String, ?> clients) {
        if (!sessionWritten || !active || clients == null || clients.isEmpty() || BlindFire.privatePhase(game)) return;
        for (var value : clients.values()) {
            if (!(value instanceof megamek.client.bot.BotClient bot) || bot.getLocalPlayer() == null) continue;
            int id = bot.getLocalPlayer().getId();
            if (bot.getGame() == game || !seats.views().containsKey(id) || seats.views().get(id) != bot.getGame()
                  || !recordedBots.add(id)) continue;
            var build = GameLogCapture.botBuild(id, bot);
            write(() -> {
                var file = dir.resolve("session.json");
                ObjectNode session;
                try (var in = Files.newInputStream(file)) {
                    session = (ObjectNode) GameLogCapture.JSON.readTree(in);
                }
                session.withArray("bots").add(build);
                for (var u : session.path("roster")) if (u.path("player").asInt() == id
                      && "Remote".equals(u.path("botType").asText()))
                    ((ObjectNode) u).put("botType", build.path("botType").asText());
                var staged = Files.createFile(dir.resolve(".session-next"));
                try {
                    GameLogCapture.append(staged, session);
                    Files.move(staged, file, StandardCopyOption.ATOMIC_MOVE, StandardCopyOption.REPLACE_EXISTING);
                } finally {
                    Files.deleteIfExists(staged);
                }
            });
        }
    }

    /** Called as the client handles a message, on the window thread. */
    void event(ObjectNode row) {
        synchronized (queueLock) {
            if (!active || failed) return;
            row.put("indexV1", ++sequence);
            if ("end".equals(row.path("type").asText())) hasEnd = true;
            if (sessionWritten) writeEvent(row);
            else waiting.add(row);
        }
    }
    private void writeEvent(ObjectNode row) {
        write(() -> GameLogCapture.append(dir.resolve(row.path("type").asText().equals("turn") ? "turns.jsonl" : "events.jsonl"), row));
    }
    private static final List<String> DISPLAY = List.of("id", "you", "x", "y", "facing", "armor", "internal", "heat", "prone", "shutdown");
    private final Map<Integer, JsonNode> displayed = new HashMap<>();

    void accept(ObjectNode sample) {
        if (!active || failed) return;
        for (var view : sample.path("views")) {
            int facing = view.path("facing").asInt(-1);
            if (facing < 0 || facing >= GameLogCapture.DIR.length) { recordingFailed(); return; }
        }
        synchronized (queueLock) { sample.put("indexV1", ++sequence); }
        boolean follow = index == frames.size()-1 && note.getText().isBlank();
        preview(sample);
        write(() -> {
            Files.createDirectories(dir);
            GameLogCapture.append(dir.resolve("frames.jsonl"),sample);
        });
        changing=true;
        slider.setMaximum(frames.size()-1);
        changing=false;
        if (follow || index < 0) select(frames.size()-1);
        else refresh();
    }
    void preview(ObjectNode sample) {
        // The timeline only needs the displayed values. Share unchanged rows between positions.
        var preview = GameLogCapture.JSON.createObjectNode();
        for (String key : List.of("frame", "phase", "turn", "round", "model"))
            if (sample.has(key)) preview.set(key, sample.get(key));
        var visible = preview.putArray("views");
        for (var view : sample.path("views")) {
            int id = view.path("id").asInt();
            var before = displayed.get(id);
            if (before == null || DISPLAY.stream().anyMatch(k -> !Objects.equals(before.get(k), view.get(k)))) {
                var changed = visible.addObject();
                for (String key : DISPLAY) if (view.has(key)) changed.set(key, view.get(key));
                displayed.put(id, changed);
            } else visible.add(before);
        }
        frames.add(preview);
    }
    void select(int target) {
        if (target < 0 || target >= frames.size()) return;
        int id = selectedId();
        index = target;
        var sample=frames.get(index);
        String name = sample.path("phase").asText().replace('_',' ').toLowerCase(Locale.ROOT);
        phase.setText("Round " + sample.path("round").asInt() + "   •   " +
            Character.toUpperCase(name.charAt(0)) + name.substring(1));
        changing=true;
        slider.setValue(index);
        var list = new DefaultComboBoxModel<String>();
        int selected = -1;
        for (var u:sample.path("views")) {
            String place = u.hasNonNull("x") ? "   •   " + GameLogCapture.loc(u.path("x").asInt(), u.path("y").asInt()) : "";
            list.addElement((u.path("you").asBoolean() ? "Friendly   " : "Enemy   ") + name(u.path("id").asInt()) + place);
            if (u.path("id").asInt() == id) selected = list.getSize() - 1;
        }
        units.setModel(list);
        if (selected >= 0) units.setSelectedIndex(selected);
        changing=false;
        describe(); refresh();
    }
    /** Unit id and design, as the game has them. */
    private final Map<Integer, String> designs = new LinkedHashMap<>();
    private final Map<String, Integer> counts = new HashMap<>();
    private final Map<Integer, Integer> number = new HashMap<>();
    void design(Entity unit) {
        design(unit.getId(), (unit.getChassis() + " " + unit.getModel()).trim());
    }
    void design(int id, String name) {
        if (designs.putIfAbsent(id, name) == null) number.put(id, counts.merge(name, 1, Integer::sum));
    }
    /** The design, with a number if two units share it. */
    String name(int id) {
        String design = designs.getOrDefault(id, "Mek");
        return counts.getOrDefault(design, 0) < 2 ? design : design + " #" + number.get(id);
    }
    JsonNode selected() {
        return index < 0 || units.getSelectedIndex()<0 ? null :
            frames.get(index).path("views").get(units.getSelectedIndex());
    }
    int selectedId() {return selected()==null ? -1 : selected().path("id").asInt();}
    void describe() {
        var u=selected();
        if (u==null) { details.setText(" "); highlight.run(); return; }
        int facing = u.path("facing").asInt(-1);
        if (facing < 0 || facing >= GameLogCapture.DIR.length) { recordingFailed(); return; }
        details.setText("Armor " + u.path("armor").asInt() + "    Internal " + u.path("internal").asInt()
            + "    Heat " + u.path("heat").asInt() + "    " + GameLogCapture.DIR[facing]
            + (u.path("prone").asBoolean() ? "   Prone" : "") + (u.path("shutdown").asBoolean() ? "   Off" : ""));
        highlight.run();
    }
    void refresh() {
        decline.setEnabled(active);
        prefAutoUpload.setEnabled(!active || submit);
        boolean ready = index >= 0 && !failed;
        prev.setEnabled(index>0);
        latest.setEnabled(ready && index+1<frames.size());
        next.setEnabled(latest.isEnabled());
        slider.setEnabled(frames.size()>1);
        units.setEnabled(ready);
        mark.setEnabled(ready && active && selected() != null && selected().hasNonNull("x"));
        flag.setEnabled(ready && active && selected() != null);
        note.setEnabled(ready && active);
        review.setText("Flags (" + flagged.size() + ")");
        review.setEnabled(!flagged.isEmpty());
        if (index>=0) progress.setText((index+1) + " / " + frames.size());
    }
    void addFlag() {
        if (selected()==null || failed || !active) return;
        int n=category.getSelectedIndex(), unit=selectedId();
        String message=note.getText();
        var sample=frames.get(index);
        write(() -> GameLogCapture.mark(dir.resolve("flags.jsonl"),sample,KINDS[n],unit,-1,message));
        flagged.add(index); actors.add(units.getSelectedIndex()); labels.add(LABELS[n]); notes.add(message);
        note.setText(""); refresh();
    }
    static void shortcut(JRootPane pane, Action toggle) {
        var map = pane.getInputMap(JComponent.WHEN_IN_FOCUSED_WINDOW);
        if (map.get(TOGGLE)==null) {
            map.put(TOGGLE,"gamelog.showLog");
            pane.getActionMap().put("gamelog.showLog",toggle);
        }
    }

    public static void installMenu(ClientGUI gui) {
        if (enabledForLocalOwner(gui)) {
            if (gui.getClient().getGame() != null) GameLogRefusals.watch(gui.getClient().getGame());
            JFrame frame = gui.getFrame();
            installMenu(frame.getJMenuBar(), frame.getRootPane(), () ->
                JOptionPane.showMessageDialog(frame, "The game log opens when a game board is available.",
                    "Game Log", JOptionPane.INFORMATION_MESSAGE));
        }
    }

    static void installMenu(JMenuBar bar, JRootPane pane, Runnable unavailable) {
        if (bar == null) return;
        for (int i=0; i<bar.getMenuCount(); i++) {
            JMenu view=bar.getMenu(i);
            if (view==null || !Objects.equals(view.getText(),Messages.getString("CommonMenuBar.ViewMenu"))) continue;
            for (Component component : view.getMenuComponents()) {
                if ("gamelog.menuItem".equals(component.getName())) return;
            }
            JMenuItem log=new JMenuItem("Game Log");
            log.setName("gamelog.menuItem");
            log.setAccelerator(TOGGLE);
            log.setToolTipText("Open local game log and review controls");
            log.addActionListener(e -> {
                Action show=pane.getActionMap().get("gamelog.openGameLog");
                if (show==null) unavailable.run();
                else show.actionPerformed(e);
            });
            view.add(log);
            return;
        }
    }

    SharePanel forMenu() {
        if (!ended) return this;
        close("Session closed");
        SharePanel fresh = new SharePanel(root,hide);
        fresh.decisionCursor = BotDecisionLog.latestSeq();
        return fresh;
    }

    private static boolean enabledForLocalOwner(ClientGUI gui) {
        return Boolean.parseBoolean(System.getProperty("megamek.gamelog.enabled",
                System.getProperty("inspector.enabled", "false")))
                && gui != null && gui.getClient() != null;
    }

    public static void attach(ClientGUI gui, BoardView board, int boardId) {
        if (boardId != 0 || !enabledForLocalOwner(gui)) return;
        SwingUtilities.invokeLater(() -> {
            if (gui.getBoardView(0)!=board || !enabledForLocalOwner(gui)) return;
            var pane=gui.getFrame().getRootPane();
            if (pane.getClientProperty(Live.class) instanceof Live previous) {
                if (previous.board==board) return;
                previous.detach();
            }
            try {
                pane.putClientProperty(Live.class,new Live(gui,board));
            } catch (Throwable unavailable) {
                pane.getActionMap().put("gamelog.openGameLog", new AbstractAction() {
                    @Override public void actionPerformed(ActionEvent event) {
                        JOptionPane.showMessageDialog(gui.getFrame(), "Local Game Log storage is unavailable.",
                                "Game Log", JOptionPane.WARNING_MESSAGE);
                    }
                });
            }
        });
    }

    /** Called on the EDT before reconnecting local bots, even when the normal sampling timer hasn't fired. */
    static boolean openingReady(ClientGUI gui) {
        if (!enabledForLocalOwner(gui) || !GameLogSettings.load().saveLogs()) return true;
        if (!(gui.getFrame().getRootPane().getClientProperty(Live.class) instanceof Live live)) return false;
        if (live.autoPending || live.log.active) live.tick();
        else if (!live.log.ended && live.log.dir == null) live.autoStartIfEnabled();
        return true;
    }

    private static final class Live {
        final ClientGUI gui;
        final BoardView board;
        final JDialog window;
        volatile SharePanel log;
        final GameLogEvents events = new GameLogEvents(this::event);
        final javax.swing.Timer timer;
        final JFrame parent;
        volatile Game recorded;
        Game observed;
        boolean connected, detached;
        final GameListenerAdapter listener = new GameListenerAdapter() {
            @Override public void gameEnd(GameEndEvent e) { conclude(); }
            @Override public void gameVictory(PostGameResolution e) { conclude(); }
        };
        final WindowAdapter parentClosed = new WindowAdapter() {
            @Override public void windowClosed(WindowEvent e) { detach(); }
        };
        int player=-1, lastRound=-1, ended=-1;
        String recordedId="";
        String previous="";
        boolean current;
        Live(ClientGUI gui, BoardView board) {
            this.gui=gui; this.board=board;
            parent=gui.getFrame();
            window=new JDialog(parent, "Game Log",false);
            window.setDefaultCloseOperation(WindowConstants.HIDE_ON_CLOSE);
            window.setAutoRequestFocus(false);
            Path output = GameLogSettings.load().outputPath(GameLogCapture.localOutput());
            log=new SharePanel(output,() -> visible(false));
            log.recover();
            mountLog();
            Rectangle bounds=parent.getGraphicsConfiguration().getBounds();
            window.setLocation(Math.max(bounds.x,Math.min(parent.getX()+parent.getWidth()-window.getWidth()-15,
                bounds.x+bounds.width-window.getWidth())),Math.max(bounds.y,parent.getY()+70));
            Action toggle = new AbstractAction() {
                public void actionPerformed(ActionEvent e) { visible(!window.isVisible()); }
            };
            shortcut(window.getRootPane(),toggle);
            shortcut(parent.getRootPane(),toggle);
            parent.getRootPane().getActionMap().put("gamelog.openGameLog", new AbstractAction() {
                @Override public void actionPerformed(ActionEvent e) { openLog(); }
            });
            window.addWindowListener(new WindowAdapter() {
                @Override public void windowClosing(WindowEvent e) { visible(false); }
            });
            board.addOverlay((g,r) -> {
                if (!window.isShowing() || !log.mark.isEnabled() || !log.mark.isSelected()) return;
                JsonNode u=log.selected();
                if (u==null || !u.hasNonNull("x") || !log.active) return;
                var pos=new megamek.common.board.Coords(u.path("x").asInt(),u.path("y").asInt());
                Point c = board.getCentreHexLocation(pos);
                c.translate(megamek.client.ui.tileset.HexTileset.HEX_W,megamek.client.ui.tileset.HexTileset.HEX_H);
                int size = board.getHexSize().width;
                Graphics2D pen=(Graphics2D)g.create();
                try {
                    pen.setRenderingHint(RenderingHints.KEY_ANTIALIASING,RenderingHints.VALUE_ANTIALIAS_ON);
                    Polygon shape=new Polygon();
                    for (int i=0; i<6; i++)
                        shape.addPoint(c.x+(int)(size*.47*Math.cos(i*Math.PI/3)),c.y+(int)(size*.47*Math.sin(i*Math.PI/3)));
                    pen.setColor(Color.BLACK); pen.setStroke(new BasicStroke(4)); pen.draw(shape);
                    pen.setColor(new Color(255,205,76)); pen.setStroke(new BasicStroke(2)); pen.draw(shape);
                } finally { pen.dispose(); }
            });
            events.seats=this::seats;
            events.reportPhase=this::reportPhase;
            events.failed=() -> {
                var target = log;
                if (SwingUtilities.isEventDispatchThread()) target.recordingFailed();
                else SwingUtilities.invokeLater(target::recordingFailed);
            };
            timer=new javax.swing.Timer(550,e -> tick());
            timer.start();
            parent.addWindowListener(parentClosed);
            GameLogSettings bootSettings = GameLogSettings.load();
            if (!bootSettings.prompted()) {
                SwingUtilities.invokeLater(this::promptFirstStartConsent);
            } else if (bootSettings.saveLogs()) {
                SwingUtilities.invokeLater(this::autoStartIfEnabled);
            }
        }
        private static final List<String> PHASES = List.of("INITIATIVE_REPORT", "MOVEMENT", "MOVEMENT_REPORT", "FIRING_REPORT", "PHYSICAL_REPORT", "END_REPORT");
        GameLogCapture.Seats seats(Game game) {
            var client = gui.getClient();
            var local = client.getLocalPlayer();
            if (game != client.getGame() || local == null) return GameLogCapture.Seats.NONE;
            return GameLogCapture.Seats.local(game, local.getId(), gui.getLocalBots());
        }

        /** The last row also has the bots' reasons that came after the last frame. */
        void event(ObjectNode row) {
            if (row.path("type").asText().equals("end") && log.active) {
                Game game = gui.getClient().getGame();
                log.decisionCursor = GameLogCapture.decisions(game, log.decisionCursor, row, seats(game));
            }
            log.event(row);
        }
        /** A frame of every report phase, also of one that is over before the timer looks. Called as the client handles a message, on the window thread. */
        void reportPhase(Game game) {
            var seat = gui.getClient().getLocalPlayer();
            var target = log;
            if (!target.active || recorded != game || seat == null) return;
            try {
                int round = events.round(game.getPhase().name(), game.getCurrentRound());
                var roster = GameLogCapture.roster(game);
                var views = seats(game);
                target.botBuilds(game, views, gui.getLocalBots());
                String key = GameLogCapture.key(game, round, roster) + views.snapshot(true);
                var frame = GameLogCapture.captureWithDecisions(game, GameLogCapture.sideOf(seat), BotDecisionLog.latestSeq(), false, views).frame().put("round", round);
                boolean end = game.getPhase() == megamek.common.enums.GamePhase.END_REPORT;
                var graphFrame = target.graph.prepare(game, seat, frame);
                SwingUtilities.invokeLater(() -> target.guarded(() -> {
                    if (log != target || !target.active || target.frames.isEmpty() || key.equals(previous)) return;
                    var last = target.frames.get(target.frames.size() - 1);
                    int since = Integer.compare(round, last.path("round").asInt());
                    if (since < 0 || since == 0 && PHASES.indexOf(frame.path("phase").asText()) < PHASES.indexOf(last.path("phase").asText())) return;
                    previous = key;
                    if (end) ended = round;
                    target.decisionCursor = GameLogCapture.decisions(game, target.decisionCursor, frame, views);
                    target.accept(frame);
                    BotDecisionLog.accepted(game, target.decisionCursor);
                    if (target.active) target.graph.accept(graphFrame);
                }));
            } catch (GameLogCapture.Unavailable unavailable) {
                // The timer says so.
            }
        }
        void conclude() {
            var completed=log;
            SwingUtilities.invokeLater(() -> completed.guarded(() -> completed.finish("Recording complete")));
        }
        void mountLog() {
            log.highlight=board.getPanel()::repaint;
            log.started=this::tick;
            log.stopped=this::stopCapture;
            log.declined=() -> {
                try {
                    GameLogRefusals.add(gui.getClient().getGame());
                } catch (IOException | RuntimeException unwritable) {
                    log.status.setToolTipText("This could not be noted on disk. If you restart the program during this match, press the button again.");
                }
            };
            log.recordChoice=() -> {
                log.refresh();
                autoPending = log.settings.saveLogs() && log.dir == null && !log.ended;
                if (log.dir == null) log.status.setText(autoPending ? "Waiting for play" : declinedHere() ? "This match is not recorded" : "Recording off");
                tick();
            };
            log.over=() -> {
                GameLogRefusals.partSaved(gui.getClient().getGame());
                visible(false);
            };
            log.notice=this::showNotice;
            if (declinedHere()) log.status.setText("This match is not recorded");
            else log.showLast();
            window.setContentPane(log);
            window.pack();
        }
        void showNotice(String text) {
            if (!parent.isDisplayable()) return;
            var pane = new JOptionPane(text, JOptionPane.PLAIN_MESSAGE, JOptionPane.DEFAULT_OPTION, null, new Object[] {"OK"});
            JDialog box = pane.createDialog(parent, "Game Log");
            box.setModal(false);
            box.setAutoRequestFocus(false);
            pane.addPropertyChangeListener(JOptionPane.VALUE_PROPERTY, e -> box.dispose());
            box.setVisible(true);
        }
        /** The game whose other players have been told. */
        private static String toldGame = "";
        /** One chat line per recorded game, once another person is in it. */
        private void tellOthers(megamek.common.game.Game game, megamek.common.Player seat) {
            String id = GameLogEvents.key(game).toString();
            if (id.equals(toldGame) || game.getPlayersList().stream().noneMatch(p -> p.getId() != seat.getId() && !p.isBot() && !p.isGhost())) return;
            toldGame = id;
            gui.getClient().sendChat("This game is being recorded with the Game Log (units, moves and attacks; no names or chat).");
        }
        /** The player's settings ask for recording and play has not started. */
        boolean autoPending;
        void autoStartIfEnabled() {
            if (detached) return;
            log.settings = GameLogSettings.load();
            log.syncSettingsUi();
            autoPending = log.settings.saveLogs();
            tick();
        }
        void autoStart() {
            if (!log.settings.saveLogs() || log.dir != null || log.ended) {
                autoPending = false;
                return;
            }
            var game = gui.getClient().getGame();
            var seat = gui.getClient().getLocalPlayer();
            if (game == null || GameLogEvents.loading(game) || seat == null
                    || game.getPhase().isUnknown() || game.getPhase().isLounge() || game.getPhase().isVictory()
                    || game.getEntitiesVector().isEmpty()) return;
            if (seat.isObserver() || seat.isGameMaster()) {
                if (!log.status.getText().equals("Waiting for a player seat")) {
                    log.status.setText("Waiting for a player seat");
                    showNotice("This match is not recorded");
                }
                return;
            }
            boolean readable = GameLogRefusals.refresh();
            if (!readable || declinedHere()) {
                autoPending = !readable;
                if (!readable && !log.status.getText().equals("This match is not recorded"))
                    showNotice("This match is not recorded");
                log.status.setText("This match is not recorded");
                return;
            }
            try {
                GameLogCapture.checkPublic(game);
            } catch (GameLogCapture.Unavailable unsupported) {
                autoPending = false;
                recordedId = GameLogEvents.key(game).toString();
                log.status.setText("This match is not recorded");
                showNotice(log.status.getText());
                return;
            }
            autoPending = false;
            log.earlierPart(GameLogRefusals.earlierPart(game));
            log.start();
        }
        void promptFirstStartConsent() {
            if (detached) return;
            GameLogSettings prefs = GameLogSettings.load();
            if (prefs.prompted()) {
                autoStartIfEnabled();
                return;
            }
            JCheckBox saveBox = new JCheckBox("Record my games on this computer", false);
            JCheckBox uploadBox = new JCheckBox("Submit logs automatically to logs.nubattlevalue.com", false);
            saveBox.addActionListener(e -> {
                if (!saveBox.isSelected()) uploadBox.setSelected(false);
            });
            uploadBox.addActionListener(e -> {
                if (uploadBox.isSelected()) saveBox.setSelected(true);
            });
            String folder = log.root.toString().replace("&", "&amp;").replace("<", "&lt;");
            JLabel summary = new JLabel("<html><body style='width:380px'>"
                + "You may optionally record your games and automatically upload them to the MMBot Arena "
                + "to help train the bots over time.<br><br>"
                + "The logs carry the map, options, units and their state (positions, damage, pilot skills and injuries), "
                + "moves and attacks you could see, decisions, and your optional annotations. "
                + "This will include games played in the MMBot Arena against other humans by default. "
                + "Your player ID is random, and pilot names and chat logs are never sent.<br><br>"
                + "Logs are saved locally at " + folder + " for your own records.<br><br>"
                + "If you choose to submit your games, they will be stored indefinitely unless you request deletion "
                + "by emailing nubattlevalue@gmail.com with your random ID (View → Game Log). "
                + "Your IP address is not stored after submission.<br><br>"
                + "You can change your choice in View → Game Log (Ctrl+Shift+L)."
                + "</body></html>");
            JPanel panel = new JPanel();
            panel.setLayout(new BoxLayout(panel, BoxLayout.Y_AXIS));
            panel.add(summary);
            panel.add(Box.createVerticalStrut(8));
            panel.add(saveBox);
            panel.add(uploadBox);
            int res = JOptionPane.showConfirmDialog(parent, panel, "Record your games for bot training data?",
                    JOptionPane.OK_CANCEL_OPTION, JOptionPane.PLAIN_MESSAGE);
            boolean saveOn = (res == JOptionPane.OK_OPTION) && saveBox.isSelected();
            boolean uploadOn = (res == JOptionPane.OK_OPTION) && uploadBox.isSelected();
            if (log.persistSettings(true, saveOn, uploadOn)) autoStartIfEnabled();
        }
        void openLog() {
            renew();
            visible(true);
        }
        /** A fresh panel once the recording has ended. */
        void renew() {
            var next=log.forMenu();
            if (next==log) return;
            stopCapture();
            recorded=null;
            connected=false;
            current=false;
            previous="";
            player=-1;
            lastRound=-1;
            ended=-1;
            log=next;
            mountLog();
        }
        boolean declinedHere() {
            var game = gui.getClient().getGame();
            return game != null && GameLogRefusals.covers(game);
        }
        /** Whether another game has begun on this board view since the last recording. */
        boolean nextGame() {
            var game=gui.getClient().getGame();
            return !recordedId.isEmpty() && game!=null && !GameLogEvents.loading(game) && !GameLogEvents.key(game).toString().equals(recordedId)
                    && !game.getPhase().isUnknown() && !game.getPhase().isLounge() && !game.getPhase().isVictory();
        }
        void visible(boolean show) {
            window.setVisible(show);
            log.highlight.run();
        }
        void stopCapture() {
            if (observed == null) return;
            observed.removeGameListener(listener);
            events.detach(observed);
            observed = null;
        }
        void beforeLoad() {
            log.finish("Game changed");
            if (!detached) {
                renew();
                autoPending = log.settings.saveLogs();
            }
        }
        void detach() {
            if (detached) return;
            detached = true;
            timer.stop();
            parent.removeWindowListener(parentClosed);
            stopCapture();
            var pane=parent.getRootPane();
            pane.putClientProperty(Live.class,null);
            pane.getActionMap().remove("gamelog.openGameLog");
            var map=pane.getInputMap(JComponent.WHEN_IN_FOCUSED_WINDOW);
            if ("gamelog.showLog".equals(map.get(TOGGLE))) {
                map.remove(TOGGLE);
                pane.getActionMap().remove("gamelog.showLog");
            }
            if (log.active) log.notice = text -> {};  // a new board view goes on recording this game
            log.close("Session closed");
            window.dispose();
        }
        void tick() {
            log.guarded(this::update);
        }
        void update() {
            if (!parent.isDisplayable() || gui.getBoardView(0)!=board
                    || !enabledForLocalOwner(gui)) {detach();return;}
            if (!log.active) {
                if (!autoPending && log.settings.saveLogs() && nextGame()) {
                    recordedId="";
                    renew();
                    autoPending=true;
                }
                if (autoPending) autoStart();
                return;
            }
            if (declinedHere()) {
                log.declineMatch();
                return;
            }
            try {
                var game=gui.getClient().getGame();
                if (observed != null && observed != game) {
                    log.finish("Game changed"); return;
                }
                if (observed == null) {
                    if (KitCapabilities.privateSeat(game)) GameLogCapture.checkPublic(game);
                    observed = game;
                    events.attach(game, this::beforeLoad);  // before the one that ends the recording
                    observed.addGameListener(listener);
                }
                boolean nowConnected = gui.getClient().isConnected();
                if (connected && !nowConnected) {
                    log.finish("Disconnected"); return;
                }
                connected = nowConnected;
                var seat=gui.getClient().getLocalPlayer();
                if (game.getPhase().isVictory() ||
                        recorded!=null && (recorded!=game || seat==null || seat.getId()!=player ||
                        game.getCurrentRound()<lastRound || game.getPhase().isLounge())) {
                    log.finish("Recording complete"); return;
                }
                if (seat==null || game.getPhase().isLounge()) {
                    log.status.setText("Waiting for play"); return;
                }
                if (seat.isObserver() || seat.isGameMaster()) {
                    if (recorded!=null) {
                        ObjectNode end=events.unfinished(game);
                        if (end!=null) event(end);
                        log.finish("Player seat changed");
                    }
                    else log.status.setText("Waiting for a player seat");
                    return;
                }
                var origin=GameLogOrigin.of(game);
                if (log.openingHeld || (!log.sessionWritten && origin != null && (origin.preparingBots
                      || GameLogEvents.loading(game) || origin.awaitingTurn(game)))) return;
                boolean opening = !log.sessionWritten && origin != null && origin.canOpen(game);
                var roster=GameLogCapture.roster(game,opening);
                int round=events.round(game.getPhase().name(),game.getCurrentRound());
                var views=seats(game);
                log.botBuilds(game, views, gui.getLocalBots());
                String key=GameLogCapture.key(game,round,roster)+views.snapshot(true);
                if (current && key.equals(previous)) return;
                // Counted up already: the units are being made ready for the next round, and the End Phase has its frame.
                if (round!=game.getCurrentRound() && round==ended) return;
                int side=GameLogCapture.sideOf(seat);
                var captured=GameLogCapture.captureWithDecisions(game,side,log.decisionCursor,opening,views);
                var rec=captured.frame().put("round",round);
                if (!key.equals(GameLogCapture.key(game,events.round(game.getPhase().name(),game.getCurrentRound()),GameLogCapture.roster(game,opening))+seats(game).snapshot(true)) || game!=gui.getClient().getGame()
                        || gui.getClient().getLocalPlayer()!=seat) return;
                if (!log.sessionWritten) {
                    log.beginSession(game,side,gui.getLocalBots(),seat.getId(),rec,opening);
                    if (opening) events.turnAt(game);
                }
                log.decisionCursor=captured.decisionCursor();
                recorded=game; recordedId=GameLogEvents.key(game).toString(); player=seat.getId(); lastRound=game.getCurrentRound();
                if (game.getPhase()==megamek.common.enums.GamePhase.END_REPORT) ended=round;
                current=true; previous=key;
                log.status.setText("Recording locally"); log.status.setToolTipText(null);
                roster.forEach(log::design);
                if (!log.openingHeld) {
                    var graphFrame = log.graph.prepare(game, seat, rec);
                    log.accept(rec);
                    BotDecisionLog.accepted(game, log.decisionCursor);
                    if (log.active) log.graph.accept(graphFrame);
                }
                if (log.active) tellOthers(game, seat);
            } catch(GameLogCapture.Unavailable unavailable) {
                if (current) log.highlight.run();
                current=false;
                log.status.setText("Waiting for public view");
                log.status.setToolTipText("Waiting for a movement or report phase under Core Rules.");
                try {
                    GameLogCapture.checkPublic(gui.getClient().getGame());
                } catch (GameLogCapture.Unavailable unsupported) {
                    log.submit = false;
                    log.finish("This match is not recorded");
                    log.tell("This match is not recorded");
                }
            }
        }
    }
}
