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
 */
package megamek.client.bot.princess;

import megamek.client.bot.AIType;

/** Princess with corrections. {@link #isPrincessFixed()} turns them on; {@link Princess} plays without them. */
public class PrincessFixed extends Princess {
    public PrincessFixed(final String name, final String host, final int port) {
        super(name, host, port);
    }

    @Override
    public boolean isPrincessFixed() {
        return true;
    }

    @Override
    public AIType getAIType() {
        return AIType.PRINCESS_FIXED;
    }
}
