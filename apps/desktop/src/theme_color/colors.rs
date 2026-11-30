// Made by scripts/mobile-theme.sh from msg-bot's palette: edit the script, not this.

use super::ThemeColor;
use reader_i18n::t;

pub const ALL: [ThemeColor; 8] = [
    ThemeColor { id: "harbor", name: t::theme_colour_harbor, light: "#4075AA", dark: "#2C6194", ink: "#FFFFFF" },
    ThemeColor { id: "lagoon", name: t::theme_colour_lagoon, light: "#208085", dark: "#006C70", ink: "#FFFFFF" },
    ThemeColor { id: "sage", name: t::theme_colour_sage, light: "#4C7F5E", dark: "#386A4B", ink: "#FFFFFF" },
    ThemeColor { id: "lavender", name: t::theme_colour_lavender, light: "#7167A8", dark: "#5D5292", ink: "#FFFFFF" },
    ThemeColor { id: "rose", name: t::theme_colour_rose, light: "#995C74", dark: "#834860", ink: "#FFFFFF" },
    ThemeColor { id: "clay", name: t::theme_colour_clay, light: "#9B6049", dark: "#864C36", ink: "#FFFFFF" },
    ThemeColor { id: "slate", name: t::theme_colour_slate, light: "#627389", dark: "#4F5F74", ink: "#FFFFFF" },
    ThemeColor { id: "heather", name: t::theme_colour_heather, light: "#82668A", dark: "#6D5276", ink: "#FFFFFF" },
];
