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
package megamek.client.bot;

import java.util.Objects;

import megamek.client.bot.caspar.Caspar;
import megamek.client.bot.princess.BehaviorSettings;
import megamek.client.bot.princess.Princess;
import megamek.client.bot.princess.PrincessFixed;
import megamek.client.bot.princess.UnifiedNativeBot;
import megamek.logging.MMLogger;

/** Creates bot clients for every {@link AIType}. */
public final class BotFactory {
    private static final MMLogger LOGGER = MMLogger.create(BotFactory.class);

    private BotFactory() {
    }

    /** Creates a started, unconnected bot with default behavior settings. */
    public static BotClient createBot(AIType aiType, String name, String host, int port) {
        return createBotInternal(aiType, name, host, port, false);
    }

    /** Creates a started, unconnected bot that deploys its own units. */
    public static BotClient createBot(AIType aiType, String name, String host, int port,
          BehaviorSettings behaviorSettings) {
        return createBot(aiType, name, host, port, behaviorSettings, false);
    }

    /** As above. With {@code manualDeploy} the player places the units of a Queen or Council bot. */
    public static BotClient createBot(AIType aiType, String name, String host, int port,
          BehaviorSettings behaviorSettings, boolean manualDeploy) {
        Objects.requireNonNull(behaviorSettings, "behaviorSettings");
        BotClient bot = createBotInternal(aiType, name, host, port, manualDeploy);
        bot.setBehaviorSettings(behaviorSettings);
        return bot;
    }

    private static BotClient createBotInternal(AIType aiType, String name, String host, int port,
          boolean manualDeploy) {
        Objects.requireNonNull(aiType, "aiType");
        Objects.requireNonNull(name, "name");
        Objects.requireNonNull(host, "host");
        LOGGER.debug("Creating {} bot '{}' for {}:{} (manualDeploy={})", aiType, name, host, port, manualDeploy);
        return switch (aiType) {
            case PRINCESS -> {
                Princess princess = new Princess(name, host, port);
                princess.startPrecognition();
                yield princess;
            }
            case PRINCESS_FIXED -> {
                PrincessFixed fixed = new PrincessFixed(name, host, port);
                fixed.startPrecognition();
                yield fixed;
            }
            case QUEEN, COUNCIL -> {
                UnifiedNativeBot nativeBot = new UnifiedNativeBot(aiType, name, host, port, manualDeploy);
                nativeBot.startPrecognition();
                yield nativeBot;
            }
            case CASPAR -> {
                Caspar caspar = new Caspar(name, host, port);
                caspar.startPrecognition();
                yield caspar;
            }
        };
    }
}
