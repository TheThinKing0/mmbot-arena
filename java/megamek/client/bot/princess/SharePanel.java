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
    volatile String logId;
    // Consent belongs to this recording. This window can still withdraw it.
    private volatile boolean submit;
    Path dir;
    int index = -1;
    Runnable started = () -> {};
    Runnable highlight = () -> {};
    final JCheckBox mark = new JCheckBox("Highlight selected unit", false);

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
        prefAutoUpload.setToolTipText("Automatically submits logs to logs.nubattlevalue.com at game end.");
        resetAnonId.setToolTipText("<html>Generate a new ID for future games. Your old IDs are listed in " + GameLogSettings.OLD_IDS
            + " in the log folder<br>on this computer, you need those if you want all old game data deleted.</html>");
        prefRow.add(prefSaveLogs);
        prefRow.add(prefAutoUpload);
        southBox.add(prefRow);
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
            write(() -> SessionExport.optIn(dir, true, true));
        }
        decisionCursor = BotDecisionLog.latestSeq();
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
            declined.run();
        }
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
                large = Files.size(zip) > GameLogUploader.MAX_UPLOAD_BYTES;
                if (large) {
                    detail = "over the " + GameLogUploader.MAX_UPLOAD_BYTES / 1024 + " KB limit";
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
    void writeSession(ObjectNode session) {
        if (!active || failed || sessionWritten) return;
        logId = session.path("anonPlayerId").asText(null);
        write(() -> {
            Files.createDirectories(dir);
            Files.writeString(dir.resolve("session.json"), session.toString() + "\n",
                    java.nio.charset.StandardCharsets.UTF_8,
                    StandardOpenOption.CREATE, StandardOpenOption.TRUNCATE_EXISTING);
        });
        synchronized (queueLock) {
            sessionWritten = true;
            waiting.forEach(this::writeEvent);
            waiting.clear();
        }
    }
    /** Called as the client handles a message, on the window thread. */
    void event(ObjectNode row) {
        synchronized (queueLock) {
            if (!active || failed) return;
            if (sessionWritten) writeEvent(row);
            else if (waiting.size() < 5000) waiting.add(row);
        }
    }
    private void writeEvent(ObjectNode row) {
        write(() -> GameLogCapture.append(dir.resolve(row.path("type").asText().equals("turn") ? "turns.jsonl" : "events.jsonl"), row));
    }
    void accept(ObjectNode sample) {
        if (!active || failed) return;
        for (var view : sample.path("views")) {
            int facing = view.path("facing").asInt(-1);
            if (facing < 0 || facing >= GameLogCapture.DIR.length) { recordingFailed(); return; }
        }
        boolean follow = index == frames.size()-1 && note.getText().isBlank();
        frames.add(sample);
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
        units.removeAllItems();
        for (var u:sample.path("views")) {
            units.addItem((u.path("you").asBoolean() ? "Friendly   " : "Enemy   ") +
                name(u.path("id").asInt())+"   •   "+GameLogCapture.loc(u.path("x").asInt(),u.path("y").asInt()));
            if (u.path("id").asInt()==id) units.setSelectedIndex(units.getItemCount()-1);
        }
        changing=false;
        describe(); refresh();
    }
    /** Unit id and design, as the game has them. */
    private final Map<Integer, String> designs = new LinkedHashMap<>();
    void design(Entity unit) {
        designs.putIfAbsent(unit.getId(), (unit.getChassis() + " " + unit.getModel()).trim());
    }
    /** The design, with a number if two units share it. */
    String name(int id) {
        String design = designs.getOrDefault(id, "Mek");
        var same = designs.keySet().stream().filter(other -> design.equals(designs.get(other))).toList();
        return same.size() < 2 ? design : design + " #" + (same.indexOf(id) + 1);
    }
    JsonNode selected() {
        return index < 0 || units.getSelectedIndex()<0 ? null :
            frames.get(index).path("views").get(units.getSelectedIndex());
    }
    int selectedId() {return selected()==null ? -1 : selected().path("id").asInt();}
    void describe() {
        var u=selected();
        if (u==null) return;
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
        mark.setEnabled(ready && active);
        flag.setEnabled(ready && active);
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
                if (u==null || !log.active) return;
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
        /** The last row also has the bots' reasons that came after the last frame. */
        void event(ObjectNode row) {
            if (row.path("type").asText().equals("end") && log.active) {
                log.decisionCursor = GameLogCapture.decisions(gui.getClient().getGame(), log.decisionCursor, row);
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
                String key = GameLogCapture.key(game, round, roster);
                var frame = GameLogCapture.captureWithDecisions(game, GameLogCapture.sideOf(seat), BotDecisionLog.latestSeq()).frame().put("round", round);
                boolean end = game.getPhase() == megamek.common.enums.GamePhase.END_REPORT;
                SwingUtilities.invokeLater(() -> target.guarded(() -> {
                    if (log != target || !target.active || target.frames.isEmpty() || key.equals(previous)) return;
                    var last = target.frames.get(target.frames.size() - 1);
                    int since = Integer.compare(round, last.path("round").asInt());
                    if (since < 0 || since == 0 && PHASES.indexOf(frame.path("phase").asText()) < PHASES.indexOf(last.path("phase").asText())) return;
                    previous = key;
                    if (end) ended = round;
                    target.decisionCursor = GameLogCapture.decisions(game, target.decisionCursor, frame);
                    target.accept(frame);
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
            if (game == null || GameLogEvents.loading(game) || seat == null || seat.isObserver() || seat.isGameMaster()
                    || game.getPhase().isUnknown() || game.getPhase().isLounge() || game.getPhase().isVictory()
                    || game.getEntitiesVector().isEmpty()) return;
            boolean readable = GameLogRefusals.refresh();
            if (!readable || declinedHere()) {
                autoPending = !readable;
                log.status.setText("This match is not recorded");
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
                + "The logs carry the map, options, units and their state each turn (positions, damage, pilot skills and injuries), "
                + "movements, decisions, and your optional annotations. "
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
                var roster=GameLogCapture.roster(game);
                int round=events.round(game.getPhase().name(),game.getCurrentRound());
                String key=GameLogCapture.key(game,round,roster);
                if (current && key.equals(previous)) return;
                // Counted up already: the units are being made ready for the next round, and the End Phase has its frame.
                if (round!=game.getCurrentRound() && round==ended) return;
                int side=GameLogCapture.sideOf(seat);
                var captured=GameLogCapture.captureWithDecisions(game,side,log.decisionCursor);
                var rec=captured.frame().put("round",round);
                for (var view:rec.get("views")) {
                    Entity unit=roster.get(view.path("slot").asInt());
                    if (unit.getId()!=view.path("id").asInt()) return;
                    ((ObjectNode)view).put("armor",unit.getTotalArmor()).put("internal",unit.getTotalInternal())
                        .put("heat",unit.getHeat()).put("prone",unit.isProne()).put("shutdown",unit.isShutDown());
                }
                if (!key.equals(GameLogCapture.key(game,events.round(game.getPhase().name(),game.getCurrentRound()),GameLogCapture.roster(game))) || game!=gui.getClient().getGame()
                        || gui.getClient().getLocalPlayer()!=seat) return;
                if (!log.sessionWritten) {
                    var sessionNode=GameLogCapture.buildSession(game,side,gui.getLocalBots(),seat.getId(),
                            log.settings.anonPlayerId());
                    log.writeSession(sessionNode);
                }
                log.decisionCursor=captured.decisionCursor();
                recorded=game; recordedId=GameLogEvents.key(game).toString(); player=seat.getId(); lastRound=game.getCurrentRound();
                if (game.getPhase()==megamek.common.enums.GamePhase.END_REPORT) ended=round;
                current=true; previous=key;
                log.status.setText("Recording locally"); log.status.setToolTipText(null);
                roster.forEach(log::design);
                log.accept(rec);
                if (log.active) tellOthers(game, seat);
            } catch(GameLogCapture.Unavailable unavailable) {
                if (current) log.highlight.run();
                current=false;
                log.status.setText("Waiting for public view");
                log.status.setToolTipText("Movement and report phases only. Core rules, two sides, up to 24 units.");
            }
        }
    }
}
