package megamek.client.bot.princess;

import java.nio.file.Files;
import java.nio.file.Path;
import megamek.MegaMek;
import megamek.common.Configuration;
import megamek.common.equipment.EquipmentType;
import megamek.common.loaders.MekFileParser;
import megamek.common.units.BipedMek;

/** Starts MegaMek with the data folder in {@code -Dmegamek.data.dir}. {@code --check-only} checks the folder and exits. */
public final class UnifiedLobbyMain {
    private UnifiedLobbyMain() {}

    public static void main(String[] args) throws Exception {
        KitCapabilities.verify();
        if (args.length == 1 && "--kit-capabilities".equals(args[0])) {
            System.out.println(KitCapabilities.verifyServer());
            return;
        }
        boolean checkOnly = (args.length == 1) && "--check-only".equals(args[0]);
        String dataProp = System.getProperty("megamek.data.dir",
                System.getProperty("queen.live.data", "")).trim();
        if (!dataProp.isEmpty()) {
            Path dataDir = Path.of(dataProp).toRealPath();
            if (!Files.isRegularFile(dataDir.resolve("images/hexes/defaulthexset.txt"))) {
                throw new IllegalArgumentException("Missing tileset data under " + dataDir);
            }
            Configuration.setDataDir(dataDir.toFile());
        }
        if (checkOnly) {
            Path resolved = Configuration.unitsDir().toPath().resolve("meks").toRealPath();
            EquipmentType.initializeTypes();
            Path qkd = resolved.resolve("3039u/Quickdraw QKD-4G.mtf");
            if (Files.isRegularFile(qkd)) {
                var entity = new MekFileParser(qkd.toFile()).getEntity();
                if (!(entity instanceof BipedMek)) {
                    throw new IllegalStateException("Expected BipedMek for " + qkd);
                }
            }
            System.out.println("DATA-READY\t" + resolved);
            return;
        }
        MegaMek.main();
    }
}
