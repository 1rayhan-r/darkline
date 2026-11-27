//! The page actions' icons, drawn as rune-kit's are (16 pt, stroked with the current colour).

use rune::Icon;

pub static ROTATE_LEFT: Icon = Icon { name: "rotate-left", view: 16.0, body: r#"<path d="M3.5 6.5A5 5 0 1 1 4 11" fill="none" stroke="currentColor" stroke-linecap="round"/><path d="M3.5 3v3.5H7" fill="none" stroke="currentColor" stroke-linecap="round" stroke-linejoin="round"/>"# };
pub static ROTATE_RIGHT: Icon = Icon { name: "rotate-right", view: 16.0, body: r#"<path d="M12.5 6.5A5 5 0 1 0 12 11" fill="none" stroke="currentColor" stroke-linecap="round"/><path d="M12.5 3v3.5H9" fill="none" stroke="currentColor" stroke-linecap="round" stroke-linejoin="round"/>"# };
pub static DUPLICATE: Icon = Icon { name: "duplicate", view: 16.0, body: r#"<rect x="5.5" y="5.5" width="7" height="8" rx="1" fill="none" stroke="currentColor"/><path d="M3.5 10.5v-7a1 1 0 0 1 1-1h5" fill="none" stroke="currentColor" stroke-linecap="round"/>"# };
pub static TRASH: Icon = Icon { name: "trash", view: 16.0, body: r#"<path d="M3 4.5h10M6.5 4.5V3h3v1.5M4.5 4.5l.5 9h6l.5-9" fill="none" stroke="currentColor" stroke-linecap="round" stroke-linejoin="round"/>"# };
pub static INSERT: Icon = Icon { name: "insert-pages", view: 16.0, body: r#"<path d="M9.5 2.5h-5a1 1 0 0 0-1 1v9a1 1 0 0 0 1 1h7a1 1 0 0 0 1-1v-7z" fill="none" stroke="currentColor" stroke-linejoin="round"/><path d="M8 7v4M6 9h4" fill="none" stroke="currentColor" stroke-linecap="round"/>"# };
pub static EXTRACT: Icon = Icon { name: "extract-pages", view: 16.0, body: r#"<path d="M9.5 2.5h-5a1 1 0 0 0-1 1v9a1 1 0 0 0 1 1h7a1 1 0 0 0 1-1v-7z" fill="none" stroke="currentColor" stroke-linejoin="round"/><path d="M8 11V7M6.2 8.8 8 7l1.8 1.8" fill="none" stroke="currentColor" stroke-linecap="round" stroke-linejoin="round"/>"# };
