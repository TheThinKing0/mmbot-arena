package megamek.client.bot.princess;

import megamek.common.CriticalSlot;
import megamek.common.units.Entity;
import megamek.common.equipment.AmmoMounted;
import megamek.common.units.Mek;

/** The state of tripods and superheavies. Core pp.236–237 and 240. BOT_BIG_MEKS=0 leaves it out. */
public final class BigMeks {
    private BigMeks() {}

    /** A group of designs and equipment that joined after release 0.1.4. On unless its setting is "0", as in the bot programs
     * (mek_groups.rs): older games need that to be replayed. */
    public static boolean group(String setting) { return !"0".equals(System.getenv(setting)); }

    public static boolean enabled() { return !"false".equals(System.getProperty("queen.x6")) && group("BOT_BIG_MEKS"); }

    /** Two identical bins share one physical slot. Reject mixed pairs until the wire
     * can distinguish them rather than collapsing different player loads. */
    static boolean second(Entity m, AmmoMounted bin, int slot) {
        if (!enabled() || !m.isSuperHeavy() || slot < 0) return false;
        CriticalSlot cs = m.getCritical(bin.getLocation(), slot);
        if (cs.getMount2() == null) return false;
        if (!cs.getMount().getType().equals(cs.getMount2().getType())) {
            throw new IllegalArgumentException("different loads in a paired critical slot");
        }
        return cs.getMount2() == bin;
    }

    static int rounds(Entity m, AmmoMounted bin, int slot) {
        int n = Math.max(0, bin.getHittableShotsLeft());
        if (enabled() && m.isSuperHeavy() && slot >= 0
              && m.getCritical(bin.getLocation(), slot).getMount2() instanceof AmmoMounted other) {
            n += Math.max(0, other.getHittableShotsLeft());
        }
        return n;
    }

    static int twist(Entity unit, int absolute) {
        int offset = Math.floorMod(absolute - unit.getFacing() + 3, 6) - 3;
        return enabled() && unit.isTripodMek() && offset == -3 ? 3 : offset;
    }

    static boolean validTwist(Entity unit, int value) {
        return enabled() && unit.isTripodMek() ? value >= -2 && value <= 3 : Math.abs(value) <= 1;
    }

    /** Core pp.236–237, 240. One versioned group shared by the wire and the Game Log.
     * The original eight-location arrays and the three rear armour indices never move. */
    public static int[] state(Entity m) {
        if (!enabled() || !(m instanceof Mek) || !(m.isTripodMek() || m.isSuperHeavy())) return new int[0];
        if (!m.isTripodMek()) return new int[]{1};
        int cl = Mek.LOC_CENTER_LEG;
        int[] v = new int[12];
        v[0] = 1;
        v[1] = Math.max(0, m.getArmor(cl));
        v[2] = Math.max(0, m.getInternal(cl));
        for (int k = 0; k < m.getNumberOfCriticalSlots(cl); ++k) {
            CriticalSlot s = m.getCritical(cl, k);
            if (s != null && s.isDamaged()) v[3] |= 1 << k;
        }
        v[4] = m.getLocationStatus(cl) == megamek.common.interfaces.ILocationExposureStatus.BREACHED ? 1 : 0;
        v[5] = m.weaponFiredFrom(cl) ? 1 : 0;
        var crew = m.getCrew();
        for (int k = 0; k < crew.getSlotCount(); ++k) {
            v[6 + k] = crew.isMissing(k) || crew.isDead(k) ? 6 : Math.min(6, crew.getHits(k));
            if (!crew.isActive(k)) v[9] |= 1 << k;
            if (crew.hasPendingConRoll(k)) v[10] |= 1 << k;
            if (crew.isKoThisRound(k)) v[11] |= 1 << k;
        }
        if (crew.getCurrentPilotIndex() != 0 || crew.getBackupPilotPos() != 1) {
            v = java.util.Arrays.copyOf(v, 14);
            v[0] = 2;
            v[12] = crew.getCurrentPilotIndex();
            v[13] = crew.getBackupPilotPos();
        }
        return v;
    }
}
