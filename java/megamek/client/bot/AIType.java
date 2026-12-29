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

import jakarta.annotation.Nullable;
import java.util.Locale;

/** The bots a player can choose. */
public enum AIType {
    PRINCESS(
          "Princess Original",
          "Princess Original",
          "Original stock MegaMek Princess AI.",
          null,
          "Princess"
    ),

    PRINCESS_FIXED(
          "Princess Fixed",
          "Princess Fixed",
          "Updated MegaMek Princess AI with Core rules fixes.",
          null,
          "PrincessFixed"
    ),

    QUEEN(
          "Queen " + AIType.BOT_VERSION,
          "Queen " + AIType.BOT_VERSION,
          "Decides faster than Council. Princess Fixed plays the turns it cannot.",
          "queen",
          "Queen " + AIType.BOT_VERSION
    ),

    COUNCIL(
          "Council " + AIType.BOT_VERSION,
          "Council " + AIType.BOT_VERSION,
          "Searches more and takes longer to decide. Princess Fixed plays the turns it cannot.",
          "council",
          "Council " + AIType.BOT_VERSION
    ),

    CASPAR(
          "Caspar",
          "Caspar (Experimental)",
          "Experimental MegaMek Caspar AI.",
          null,
          "Caspar"
    );

    /** The new bots a player can add, in the order of the Add Bot window. */
    public static final java.util.List<AIType> OFFERED = java.util.List.of(QUEEN, COUNCIL);

    /** Shown after the names Queen and Council. */
    public static final String BOT_VERSION = "v0.2.1";

    private final String displayName;
    private final String radioLabel;
    private final String tooltip;
    private final @Nullable String nativeRole;
    private final String defaultBotName;

    AIType(String displayName, String radioLabel, String tooltip, @Nullable String nativeRole,
          String defaultBotName) {
        this.displayName = displayName;
        this.radioLabel = radioLabel;
        this.tooltip = tooltip;
        this.nativeRole = nativeRole;
        this.defaultBotName = defaultBotName;
    }

    public String displayName() {
        return displayName;
    }

    public String radioLabel() {
        return radioLabel;
    }

    public String tooltip() {
        return tooltip;
    }

    /** Whether a bot program plays this type, through {@link megamek.client.bot.princess.UnifiedNativeBot}. */
    public boolean isNativeBot() {
        return nativeRole != null;
    }

    /** The name the bot program knows itself by, or {@code null}. */
    public @Nullable String nativeRole() {
        return nativeRole;
    }

    public String defaultBotName() {
        return defaultBotName;
    }

    /** Finds a type by enum name, display name or program name, ignoring case; {@code null} if there is none. */
    public static @Nullable AIType fromString(@Nullable String value) {
        if (value == null) {
            return null;
        }
        String trimmed = value.trim();
        if (trimmed.isEmpty()) {
            return null;
        }
        String normalized = trimmed.replace('-', '_');
        for (AIType aiType : values()) {
            if (aiType.name().equalsIgnoreCase(trimmed)
                  || aiType.defaultBotName.equalsIgnoreCase(trimmed)
                  || aiType.name().equalsIgnoreCase(normalized)
                  || aiType.displayName.equalsIgnoreCase(trimmed)
                  || ((aiType.nativeRole != null) && aiType.nativeRole.equalsIgnoreCase(trimmed))) {
                return aiType;
            }
        }
        return switch (normalized.toLowerCase(Locale.ROOT)) {
            case "princess_fixed", "princess fixed" -> PRINCESS_FIXED;
            case "princess original" -> PRINCESS;
            default -> null;
        };
    }
}
