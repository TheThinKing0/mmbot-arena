/*
 * Copyright (C) 2026 The MegaMek Team. All Rights Reserved.
 *
 * This file is part of MegaMek.
 *
 * MegaMek is free software: you can redistribute it and/or modify
 * it under the terms of the GNU General Public License (GPL),
 * version 3 or (at your option) any later version,
 * as published by the Free Software Foundation.
 *
 * MegaMek is distributed in the hope that it will be useful,
 * but WITHOUT ANY WARRANTY; without even the implied warranty
 * of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.
 * See the GNU General Public License for more details.
 *
 * A copy of the GPL should have been included with this project;
 * if not, see <https://www.gnu.org/licenses/>.
 *
 * NOTICE: The MegaMek organization is a non-profit group of volunteers
 * creating free software for the BattleTech community.
 *
 * MechWarrior, BattleMech, `Mech and AeroTech are registered trademarks
 * of The Topps Company, Inc. All Rights Reserved.
 *
 * Catalyst Game Labs and the Catalyst Game Labs logo are trademarks of
 * InMediaRes Productions, LLC.
 *
 * MechWarrior Copyright Microsoft Corporation. MegaMek was created under
 * Microsoft's "Game Content Usage Rules"
 * <https://www.xbox.com/en-US/developers/rules> and it is not endorsed by or
 * affiliated with Microsoft.
 */
package megamek.client.bot.princess;

import java.util.Collections;
import java.util.Set;
import java.util.WeakHashMap;

import megamek.common.game.Game;
import megamek.common.units.Entity;

/** Tells code without a bot to ask that it works for {@link PrincessFixed}. */
public final class PrincessFixes {
    /** The type of the extra parameter of the constructors that only PrincessFixed calls. */
    static final class Rules {
        private Rules() {}
    }

    static final Rules RULES = new Rules();

    private static final Set<Game> GAMES = Collections.synchronizedSet(Collections.newSetFromMap(new WeakHashMap<>()));

    private PrincessFixes() {}

    /** Notes the two games a PrincessFixed plans on: the client's and the one of its background thread. */
    static void remember(Princess bot, Game planned) {
        if ((bot != null) && bot.isPrincessFixed()) {
            GAMES.add(bot.getGame());
            GAMES.add(planned);
        }
    }

    /** Whether the unit is in the game of a PrincessFixed. */
    public static boolean plays(Entity unit) {
        return GAMES.contains(unit.getGame());
    }
}
