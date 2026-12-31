package megamek.client.bot.princess;

import java.awt.*;
import java.awt.event.*;
import java.io.IOException;
import java.time.*;
import java.time.format.DateTimeFormatter;
import java.util.*;
import java.util.List;
import java.util.function.Consumer;
import javax.swing.*;
import javax.swing.table.AbstractTableModel;
import megamek.client.ui.clientGUI.ClientGUI;
import static megamek.client.bot.princess.StepBackStore.Point;

/** Draft copy for review. A separate menu and consent, independent of Game Log preferences. */
final class StepBackPanel extends JPanel {
    private static final DateTimeFormatter WHEN = DateTimeFormatter.ofPattern("d MMM · HH:mm");
    private final JCheckBox enabled = new JCheckBox("Autosave games I host");
    private record GameChoice(UUID id, String label) {
        @Override public String toString() { return label; }
    }
    private final JComboBox<GameChoice> games = new JComboBox<>();
    private final List<List<Point>> groups = new ArrayList<>();
    private List<Point> rows = List.of();
    private final JButton play = new JButton("Load");
    private final JLabel status = new JLabel(" ");
    private final JTable table = new JTable(new AbstractTableModel() {
        public int getRowCount() { return rows.size(); }
        public int getColumnCount() { return 3; }
        public String getColumnName(int i) { return List.of("Round", "Phase", "Saved").get(i); }
        public Object getValueAt(int i, int col) {
            Point p = rows.get(i);
            return switch (col) {
                case 0 -> p.round();
                case 1 -> phase(p);
                default -> when(p);
            };
        }
    });

    private static String when(Point p) {
        return WHEN.format(Instant.ofEpochMilli(p.time()).atZone(ZoneId.systemDefault()));
    }

    static String phase(Point p) {
        return switch (p.phase()) {
            case "MOVEMENT" -> "Movement";
            case "FIRING" -> "Ranged Attack";
            default -> p.phase().replace('_', ' ').toLowerCase(Locale.ROOT);
        };
    }

    StepBackPanel(List<Point> points, boolean on, boolean running, Consumer<Boolean> toggle, Consumer<Point> launch) {
        super(new BorderLayout(0, 14));
        setBorder(BorderFactory.createEmptyBorder(20, 22, 18, 22));
        JPanel top = new JPanel(new GridLayout(0, 1, 0, 4));
        var title = new JLabel("Autosaves");
        title.setFont(title.getFont().deriveFont(Font.BOLD, title.getFont().getSize2D() + 7));
        top.add(title);
        enabled.setSelected(on);
        enabled.addActionListener(e -> toggle.accept(enabled.isSelected()));
        top.add(enabled);
        add(top, BorderLayout.NORTH);
        JPanel center = new JPanel(new BorderLayout(0, 8));
        Map<UUID, List<Point>> byGame = new LinkedHashMap<>();
        for (var p : points) byGame.computeIfAbsent(p.match(), k -> new ArrayList<>()).add(p);
        for (var group : byGame.values()) {
            var p = group.getFirst();
            groups.add(group);
            games.addItem(new GameChoice(p.match(), (p.title().startsWith("Round ") ? p.title() + "   ·   " : "") + when(p)));
        }
        games.getAccessibleContext().setAccessibleName("Autosaves");
        games.addActionListener(e -> selectGame());
        games.setEnabled(!groups.isEmpty());

        if (!groups.isEmpty()) center.add(games, BorderLayout.NORTH);
        table.setSelectionMode(ListSelectionModel.SINGLE_SELECTION);
        table.setRowHeight(Math.max(28, table.getFontMetrics(table.getFont()).getHeight() + 10));
        table.getTableHeader().setReorderingAllowed(false);
        table.getColumnModel().getColumn(0).setPreferredWidth(75);
        table.getColumnModel().getColumn(1).setPreferredWidth(290);
        table.getColumnModel().getColumn(2).setPreferredWidth(150);
        table.setPreferredScrollableViewportSize(new Dimension(565, table.getRowHeight() * 6));
        table.setFillsViewportHeight(true);
        table.getSelectionModel().addListSelectionListener(e -> play.setEnabled(table.getSelectedRow() >= 0));
        var scroll = new JScrollPane(table);
        scroll.setColumnHeaderView(table.getTableHeader());
        if (groups.isEmpty()) {
            var empty = new JLabel("No autosaves yet.", SwingConstants.CENTER);
            empty.setPreferredSize(table.getPreferredScrollableViewportSize());
            center.add(empty);
        } else center.add(scroll);
        add(center);
        JPanel footer = new JPanel(new BorderLayout(0, 10));
        footer.add(status, BorderLayout.NORTH);
        var actions = new JPanel(new BorderLayout(12, 0));
        var close = new JButton("Close");
        close.addActionListener(e -> SwingUtilities.getWindowAncestor(this).dispose());
        actions.add(close, BorderLayout.WEST);
        actions.add(play, BorderLayout.EAST);
        footer.add(actions, BorderLayout.SOUTH);
        add(footer, BorderLayout.SOUTH);
        play.addActionListener(e -> {
            int index = table.getSelectedRow();
            if (index >= 0) launch.accept(rows.get(index));
        });
        selectGame();
        status.setText("Loading starts a separate game with new dice. Autosaves stay on this computer.");
        if (StepBack.problem() != null) status.setText(StepBack.problem());
    }

    private void selectGame() {
        int i = games.getSelectedIndex();
        rows = i >= 0 && i < groups.size() ? groups.get(i) : List.of();
        ((AbstractTableModel) table.getModel()).fireTableDataChanged();
        play.setEnabled(!rows.isEmpty());
        if (!rows.isEmpty()) table.setRowSelectionInterval(0, 0);
    }

    static void install(JFrame frame, ClientGUI gui) {
        JMenuBar bar = frame.getJMenuBar();
        if (bar == null || bar.getMenuCount() == 0 || bar.getMenu(0) == null) return;
        JMenu menu = bar.getMenu(0);
        JMenuItem item = new JMenuItem("Autosaves…");
        item.addActionListener(e -> showSaves(frame, gui));
        menu.add(item);
    }

    private static void showSaves(JFrame frame, ClientGUI gui) {
        try {
            var store = StepBackStore.local();
            var dialog = new JDialog(frame, "Autosaves", true);
            dialog.setDefaultCloseOperation(WindowConstants.DISPOSE_ON_CLOSE);
            boolean running = gui != null && !gui.getClient().getGame().getPhase().isLounge()
                  && !gui.getClient().getGame().getPhase().isVictory();
            var panel = new StepBackPanel(store.list(), store.enabled(), running, value -> {
                try { store.enable(value); }
                catch (IOException problem) {
                    dialog.dispose();
                    StepBack.error(frame, "The autosave setting could not be changed.");
                }
            }, point -> {
                dialog.setDefaultCloseOperation(WindowConstants.DO_NOTHING_ON_CLOSE);
                dialog.setCursor(Cursor.getPredefinedCursor(Cursor.WAIT_CURSOR));
                dialog.getGlassPane().setVisible(true);
                ((StepBackPanel) dialog.getContentPane()).play.setEnabled(false);
                new SwingWorker<Void, Void>() {
                    @Override protected Void doInBackground() throws Exception {
                        StepBack.play(gui, point);
                        return null;
                    }

                    @Override protected void done() {
                        dialog.dispose();
                        try { get(); }
                        catch (Exception problem) {
                            StepBack.error(frame, "The game could not be saved or loaded.");
                        }
                    }
                }.execute();
            });
            dialog.setContentPane(panel);
            dialog.pack();
            dialog.setLocationRelativeTo(frame);
            dialog.setVisible(true);
        } catch (Exception problem) {
            StepBack.error(frame, "The autosave folder could not be opened.");
        }
    }
}
