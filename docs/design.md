# Design

The desktop app reads as a sibling of OpenCode (Rune) and Deadbolt: the same tokens, type,
icons and shell components (rune-kit, `rune-theme-opencode`), arranged for one job, reading.
The page is the focus; everything else is quiet, small and out of the way. Nothing here may
cost startup time or memory (`docs/perf.md`): no animation that runs while reading, no extra
fonts, no work before the first page.

## What comes from where

| | OpenCode (Rune) | Deadbolt | Here |
|---|---|---|---|
| Tokens | `@opencode/ui` v2 palette (its own `Pal` over the theme) | `rune_theme_opencode::kit(dark)` | `rune_theme_opencode::kit(dark)`, as Deadbolt |
| Window | `bg_deep`, tabs in the titlebar, the page in a raised frame | content under a transparent titlebar, `SplitView` | OpenCode's: tabs in the band, one raised frame |
| Find | a floating card at the top right of the view it searches | | OpenCode's card |
| Rows | `SidebarRow` | `SidebarRow` (two lines) | `SidebarRow`, one line, page number at the end |
| Motion | springs on chrome, instant hover | immediate changes, no hover fades | Deadbolt's rule: nothing moves unless it moves |
| Menus | native on macOS, drawn elsewhere | native app menu items | native menu bar; `Tx::popup_menu` context menus |

## Theme and tokens

- **One source:** `rune_theme_opencode::kit(dark)`, the Kit both references build from, read
  through `kit.c` (palette), `kit.ty`, `kit.radius` and `kit.elevation`. No colours in the app
  but the paper and its highlights (below).
- **Light and dark follow the system** (`Cx::system_dark`), every frame; no setting.
- **Surfaces:** the window and the titlebar band are `bg_deep`; the frame (toolbar and pages) is
  `bg_base` with 10 pt corners and `elevation.raised`, 8 pt in from the window's sides and
  foot, as OpenCode's session frame. Its contents clip to those corners (OpenCode's
  `overflow: hidden`), on an inner box: a rectangular clip let the pages' canvas paint square
  corners over the round ones and the ring, and `clip_rounded` on the frame itself would clip
  its shadows. Its edge is the elevation's 0.5 pt ring, one device pixel at 2× and a half-lit
  pixel at 1×, as Chrome draws OpenCode's (checked pixel by pixel). The light line 8 pt
  outside it on macOS is the system's own window rim. The canvas behind the pages is `layer_02` in light (white
  paper needs a ground to sit on) and `bg_base` in dark (dim around a bright page); with no
  document showing, `bg_base` in both.
- **Accent:** the theme's blue (`bg_accent`, `border_focus`) only for focus, the drop target and
  text selection. Nothing else is coloured.
- **The paper is white in both modes.** Highlights sit on paper, not on the theme, so they use
  the theme's light scales whatever the mode: hits `amber` 9 at 40%, the current hit `ember` 9 at
  45%, the selection `bg_accent` at 28%.

## Typography

Rune's built-in Inter (Regular, Medium, SemiBold) is the theme's family, so the app registers no
fonts: the theme's variable Inter and Plex Mono would add 1.2 MB to the binary and a parse at
start for weights we don't need. Sizes are the kit's: `ty.ui` (13/20) for controls and rows,
`ty.ui_medium` for titles, `ty.small` (11) for counts and pills. Numbers that change while you
read (page, zoom, hit count) use tabular figures, so nothing shifts.

## Spacing, radii, icons

The kit's radii (`radius.md`, 6 pt, for controls and rows) and OpenCode's shell metrics: the
36 pt band with 28 pt tabs on macOS (44 pt elsewhere), the 8 pt shell inset, a 40 pt toolbar with
28 pt controls, a 260 pt sidebar. Icons are the theme's 16 pt stroke set
(`rune_theme_opencode::icons`); no text glyphs as icons (a glyph outside Rune's font loads the
system's fallback fonts before the first frame, `docs/rune-gaps.md` 7).

## The window

- **Titlebar and tabs:** rune-kit's `WindowTitlebar` and `TabStrip`, laid out as OpenCode's top
  tabs (traffic lights centred on the tabs, 74 pt kept for them, `+` after the last tab, shrink
  then scroll, drag to reorder, middle-click closes). A tab's right-click: Close Tab, Close Other
  Tabs, Close Tabs to the Right, Show in Finder.
- **Toolbar** (the frame's first 40 pt; empty space drags the window): at the leading end the
  outline toggle (when the document has one) and the page, `12 / 340`, which turns into a
  go-to-page field when clicked; at the trailing end zoom out, the zoom (`100%`, a menu of
  Fit Width, Fit Page and 50–400%), zoom in, then Markup, Tools and Find. With no tab open there
  is no toolbar. Ghost icon buttons, muted until hovered, as OpenCode's titlebar buttons. Fit
  Width and Fit Page live in the zoom's menu and the View menu rather than as two more buttons.
- **Tooltips:** every button's `help` and shortcut draw as rune-kit's compact tooltip
  (`TooltipStyle::help_look`, set once in the view, as OpenCode does): its name and the keycaps,
  after 0.6 s, on macOS too instead of AppKit's later plain one.
- **Tools row.** Tools (`grid-plus`, ⌥⌘T, View ▸ Tools, the macOS Show Toolbar chord) opens a
  second 40 pt row under the toolbar, as Markup does, of the most-used document commands, icons
  only, each with its name and shortcut as a tooltip: Rotate Left and Right, Crop | Insert from
  File, Extract Pages | Sign, Stamp, Number Pages | Reduce File Size, Encrypt. Crop (`crop`, ⌘K)
  joins the first group once the `crop` branch merges: it changes the page's geometry, as the
  rotations do, and is as common. Back and Forward, Add Bookmark and Generate Outline have tool
  ids but stay out of the default, in the customiser's grid: Back and Forward are keys and links
  first, and bookmarks belong to the outline panel; the row stays lean and is the user's to grow. Delete and reordering
  stay in the thumbnails (⌫, drag), Properties in File and Add Image in Edit (and a drop), as
  rarer or less safe from a toolbar; any entry with a tool id can join the row later.
  - **One extra row at a time:** while markup mode is on its row takes this one's place, and
    gives it back when it closes; Tools from markup mode goes straight to the tools.
  - **One table:** a tool is a `menu.rs` entry with a tool id and icon (`Entry::tool`), so it runs,
    names and greys out exactly as its menu item does; the row adds no logic. It shows an
    ordered list of ids, `tools::DEFAULT` (`|` between groups) unless the session holds the
    user's own (`tool_ids`). Print (`print`, after Encrypt) and Sign join as entries with tool
    ids and an id in `DEFAULT`.
  - **Customising:** the sliders button at the row's end (and View ▸ Customize Toolbar…) opens a
    panel under it: a grid of every entry with a tool id that isn't in the row, read from
    `menu::entries()` (so tools other branches add appear by themselves), and a Divider, which
    is always offered. Drag a tile onto the row, or click it to add it at the end; drag a tool
    along the row and the gap it would land in opens, its neighbours springing aside. Dragged a
    little off the row it stays the row's, a light ghost (30%) holding its slot, and goes back
    there when let go; past 44 pt it turns into a trash can and is removed on release, back in
    the grid. Dropped on the panel it goes back to the grid too. Reset to Default (greyed while
    the row is the default), Done, the sliders button again and Esc close it.
  - **From the keyboard:** a tool in the row being customised takes focus (Tab); ⌫ or Delete
    gives it back to the grid, ⌥← and ⌥→ move it. The grid's tiles add themselves on Space or
    Return. On macOS they and Done are buttons, so Tab reaches them only with the system's
    Keyboard Navigation on, like every other button here.
  - **Cheap to drag:** the dragged tool is one element in the popup layer following the
    pointer through a live offset; a move rebuilds the view only when the slot it would land in
    changes. While dragging at 120 Hz, frame CPU is p50 0.1 ms, p95 0.7 ms, p99 2.3 ms (Linux,
    load 16) and p50 0.3 ms, p95 1.3 ms, p99 3.2 ms (M5, load 25): the same as moving the
    pointer without dragging. Nothing runs until the panel opens; the saved list is the
    session's `tool_ids` (none while it equals `DEFAULT`).
  - **Narrow windows:** what doesn't fit the frame's width goes into ⋯ at the row's end, worked
    out from the buttons' known widths, no layout read back.
  - **Remembered:** whether the tools row and markup mode are on is saved with the session and
    read with it before the window exists (no extra file read); the first page renders for the
    shorter viewer.
- **Buttons don't take focus from a click**, as on macOS: every button in the chrome (the
  toolbar's, the find card's, the markup row's, `+`) is built with
  `preserve_focus_on_press(true)`, so after a click Space still pages and pans and a field
  keeps its caret. Tab still reaches them as the system's keyboard navigation setting asks
  (Rune follows it).
- **Sidebar (outline):** rune-kit's `Sidebar` with `SidebarRow`s on `bg_deep`, beside the frame
  as OpenCode's sidebar sits beside its session. Rows indent by depth and show their page at the
  end; the entry the reader is in (the last one at or before the current page) is selected.
  Virtual rows, so a 1000-entry outline costs only what's on screen. Thumbnails, later, go in
  the same sidebar.
- **Find bar:** OpenCode's card, pinned 8 pt from the canvas's top right: 32 pt, the search
  icon, the field, the count (`3/27`, or "No matches"), previous and next, close. It floats over
  the pages instead of pushing them down, so opening it moves nothing.
- **Empty state:** centred in the frame: "Open a PDF", the shortcut and the drop hint, an Open…
  button, and the files closed most recently (up to five; click to open). Dragging a PDF over
  the window rings the frame in the accent at once (as Deadbolt's drop zone lights) and clears
  the same way.
- **Status pills:** small (`ty.small`), on `bg_base` with `elevation.floating`, at the bottom
  centre of the canvas, never over the page's corner: "Recognizing text…" while OCR runs on a
  page in view. No spinner: a spinner redraws every frame for as long as it shows.
- **Errors:** a document that can't be opened shows its name and the reason, centred, in place
  of the pages.

## Editing

Editing (the `edit` branch, `apps/desktop/src/edit/`) uses the same tokens and components and
keeps reading the default: nothing about editing shows until it's asked for.

- **One sidebar, two views.** Pages (thumbnails) and Outline share the sidebar beside the frame,
  as Preview's do; a rune-kit `SegmentedControl` (Pages, Outline) heads it in a 40 pt row level
  with the frame's toolbar. ⌘\ shows or hides the sidebar; ⌥⌘2 opens Pages and ⌥⌘3 Outline
  (Preview's chords). A document without an outline shows Pages with no switch. Width 260.
- **Thumbnails:** virtual rows (only those near the view are built), each rendered at about
  320 px through the page renderer: a quarter of the pixels of the viewer's 640 px previews, and
  most pages in the sidebar have no preview yet anyway. So a thumbnail is drawn no wider than
  160 pt, where 320 px stays sharp at 2x. White with `elevation.raised` like the pages, its
  number under it in `ty.small`; the current page ringed 2 pt in `border_focus`, selected ones
  on `c.pressed`. Click selects, ⌘-click and ⇧-click add; dragging moves the whole selection
  together (the editor's own drag: rune-kit's `Reorder` moves one `SidebarRow`); ⌫ deletes the
  selected pages; right-click: Rotate Left, Rotate Right, Duplicate, Delete, Insert Blank Page,
  Insert from File…, Extract….
- **Markup is a mode.** A Markup button (the theme's pencil, ⇧⌘A as in Preview) in the toolbar's
  trailing group, before Find, opens a second 40 pt row under the toolbar: the tools as ghost
  icon buttons in two groups, a divider between: what annotates (Select, Highlight, Underline,
  Strike-through, Note, Ink, Rectangle, Arrow, Sign; two shapes need no popover of their own)
  and what changes the page itself (Redact, Edit Text); then the colour, and Undo and Redo at its
  end. Edit Text outlines the page's lines faintly while it's the tool, opens a line for typing
  in place with its font named in a chip under the field, and keeps the text cursor.
  The button again, or Esc with no tool in use, closes it. Over the pages, the text tools keep
  the text cursor, the drawing tools (Note, Ink, Rectangle, Arrow, Redact) show
  `Cursor::Crosshair`, and Select the arrow. The mode survives a restart (the session), and
  `chrome::viewport_in` counts its row.
- **Sign** belongs in the markup row: placing a signature is a click on the page, which markup
  mode handles, as Preview keeps Signature in its markup toolbar. Fill & sign is the most-used
  signing task, so the tools row and Edit ▸ Sign… reach it too: one entry (tool id `sign`,
  the markup row's pen icon) whose action turns markup mode on and opens the signature pop-up
  under the markup row's Sign button, so signing always happens in one place.
- **Add Image** (not "Insert Image": the Insert items add pages, this adds to a page): Edit, in
  the group with Sign…, Stamp… and Number Pages…, since all four put something on a page. The
  other way in is an image dropped on a page, which rings that page in the accent while it's
  over it, as a PDF over the window rings the frame. A tool id (`image`, the theme's `photo`) but
  not in the default row.
- **Crop is a mode**, as Markup is. Edit ▸ Crop… ⌘K (Preview's shortcut) and the tools row's Crop
  (tool id `crop`, two crop marks drawn for it, as the theme has none; not in the default row
  yet) open a 40 pt row under the toolbar in place of the tools row: Apply to (This Page, All,
  Odd, Even, Range, a `SegmentedControl`; Range adds a Pages field), a divider, Fit to Content,
  Reset Crop and Page Size…, a short muted note ("Hides what's outside the box. Redact removes
  content."), and Cancel (Esc) and Crop (Return) at its end. On the page the box starts fitted to
  what the page draws, 6 pt out; the rest of the page is dimmed (black at 35%), the box's edge is
  `border_focus` with eight white handles, and a dark pill gives its size in millimetres and
  inches. A press on an edge or handle pulls it, inside moves the box, outside draws a new one;
  the cursor says which. Crop and markup close each other; `chrome::viewport_in` counts the row.
- **Page Size…** (Edit, and the crop row) asks in a `Dialog`: Size (Letter, A4, Legal, A3, A5, or
  Custom with width, height and mm, in or pt), Content (Scale to Fit, or Keep Size, Centred) and
  the same Pages choice; its note counts the pages and says each keeps its orientation.
- **Colours.** Annotations sit on paper, so they take the theme's light scales in both modes:
  yellow `solaris`, green `apple`, blue `blue`, purple `lilac`, red `ember`, black `ink`. Highlights
  are step 9 at 40% (as search hits), underline, strike-through, ink and shapes step 11, opaque;
  a note's icon is filled with step 9 (step 11's yellow is a dark brown).
  The colour is a swatch that opens a rune-kit `Popover` of the six; the last one used stays.
- **Edited tabs:** `TabItemStatus::Unread` with `TabWords { unread: "Edited", .. }`: rune-kit
  draws its dot by the close button and says "Edited" to assistive tech. The window title gains
  " — Edited", as macOS documents do.
- **Save:** ⌘S saves in place, ⇧⌘S Save As…. Closing an edited tab, or quitting with one, asks
  in rune-kit's `Dialog`: "Save changes to “name.pdf”?", with Don't Save, Cancel and Save (the
  default, Return), in macOS's order; Esc cancels. With several edited tabs it asks for each.
- **Redaction:** marked areas show as a `border_strong` outline over a faint black wash until
  applied; Apply Redactions asks first (`Dialog`, a danger button), since it removes content.
- **Forms:** fields get an accent wash (`bg_accent` at 10%) and the accent focus ring; Tab and
  ⇧Tab move between them.
- **Document tools** (Reduce File Size, Encrypt, Properties, Stamp, Number Pages): no toolbar
  buttons; each asks in a rune-kit `Dialog`. They live in menus by what they act on:
  - Stamp… and Number Pages… act on pages: the thumbnails' right-click menu and Edit, after the
    page tools and a separator.
  - Reduce File Size…, Encrypt… and Properties… act on the file: File, after Save As…. They aren't
    in the page's right-click menu, which keeps to what's under the pointer (Copy, Select All,
    the fits), as Preview's does.
  - **Reduce File Size**, not Compress: on macOS "Compress" makes a zip (Finder's File ▸
    Compress), and Preview and Acrobat both say Reduce File Size. Its dialog shows the saving,
    then Save Copy… (the default) opens the save sheet with "name (reduced).pdf"; replacing the
    original goes through the sheet's own Replace, never a silent rewrite outside Save.
  - **One Encrypt… item.** On an encrypted file its dialog is Password, with Change Password
    and Remove Password, since the menu bar's items are fixed and a separate Remove Password…
    would do nothing on most files.
- **Menus:** File gains Save ⌘S and Save As… ⇧⌘S, then Reduce File Size… and Encrypt…, then
  Properties…; Edit takes Undo and Redo (Rune's standard items), then Rotate Left ⌘L, Rotate
  Right ⌘R, Duplicate Pages, Delete Pages, Insert Blank Page, Insert from File… and Extract
  Pages…, then Crop… ⌘K and Page Size…, then Stamp… and Number Pages…; View gains Pages ⌥⌘2, Outline ⌥⌘3 and Markup ⇧⌘A. All
  `keys_first`.
- **Where it plugs in:** `chrome.rs` and `viewer.rs` are the design branch's. The editor adds
  its button to `chrome::toolbar`'s trailing group, its row to `chrome::frame` under the
  toolbar and the switch to `chrome::sidebar`; in `viewer.rs` the page's drag, its overlay of
  annotations and the cursor over the pages each call into `edit::markup`. Everything else
  stays in its own module, so the branches meet in those few lines.

## Moving around the pages

As Preview, Acrobat and Chrome's viewer do, on each axis where the pages are wider or taller than
the view. On an axis they fit they sit in the middle and don't scroll, as in Preview; the margins
around them give way before an axis scrolls, so a page about as wide as the view doesn't move
sideways.

- **Trackpad:** two fingers pan, with the system's momentum. Where only one axis scrolls, a
  gesture moves that one. Zoomed in, where both do, a gesture that starts clearly along one axis
  (more than twice as much as across) keeps to it, so reading down a column doesn't drift; any
  other moves freely. Where nothing scrolls, it picks the axis it starts along. Its coast keeps
  what it picked. On macOS the fingers pull past an edge against a rubber band
  (UIScrollView's curve, after 10 points of slack), vertically even when the pages fit, never
  sideways where they fit; lifting them springs the pull back and drops that gesture's coast. A
  coast that reaches an edge bounces once and stops there; it never pulls. A new touch catches a
  spring-back where it is. The pull lives only in the live offset, so it costs no layout and no
  tiles. On Linux and Windows the edges stop a trackpad without a pull.
- **Pinch:** zooms about the fingers; the edges and the centring hold the pages during the pinch,
  so it ends where it is drawn.
- **Mouse:** the wheel scrolls down, Shift+wheel and a tilt or horizontal wheel sideways.
- **Hand:** hold Space and drag, or drag with the middle button; the cursor is Rune's open hand
  while Space is held and the closed hand while panning. Space pages when it's let go without a
  drag. A plain drag still selects text, and a markup drawing tool keeps Space-drag for
  drawing. No hand-tool mode.
- **Keys:** the arrows scroll both axes; Space, Page Up/Down, Home and End page.
- **Zoom** keeps the point under the pointer still (pinch, ⌘+wheel) or the view's centre (⌘+,
  ⌘−, the zoom menu), on both axes.
- **Scroll bars:** two thin overlay thumbs (`text_faint` at 80% with a light edge, as the system's read over any
  page; 6 pt, inset 2 pt), shown while
  scrolling and faded after, or always when the system says so. They follow live values, so
  scrolling never rebuilds the view. They don't take drags.

## Page layouts (spec)

One idea carries it: **pages per row**, 1, 2, 4, 8 or 16, like the zoom levels of Photos' grid.
1 is today's column, 2 a book spread, 4 to 16 an overview of the whole document. Moving between
them is a zoom, not a mode switch.

- **Layouts.**
  - **1 — single:** as now.
  - **2 — two pages:** a book spread, pages at the same height, 12 pt apart (the column's gap).
    Two options: **Cover Page Alone** (page 1 on its own on the right, then 2–3, 4–5, as printed
    books and Preview's "Show Cover" do) and **Right to Left** (spreads read right to left).
    Both are on by default when the PDF asks for them (`/PageLayout TwoPageRight`,
    `/ViewerPreferences /Direction /R2L`), until the reader chooses.
  - **4, 8, 16 — grid:** that many columns of pages scaled to the frame's width, page number under
    each page in `ty.small`, the current page ringed 2 pt in `border_focus` (the thumbnails'
    look). Both options apply here too: Right to Left mirrors the rows, and Cover Page Alone puts
    page 1 in the first row's second cell, an empty one before it, so 2–3, 4–5 line up as spreads
    across the grid.
  - No continuous slider: five steps are easier to hit, name and come back to than a value.
- **Where it lives.**
  - **Toolbar:** one button left of the zoom, its icon drawn from the current count (one, two, four
    small pages). It opens a popover with a `SegmentedControl` (1 · 2 · 4 · 8 · 16) and, under it,
    the two options as checkboxes, greyed only at 1 per row, where they have no effect, with why
    in their tooltips. A press on an option or its label never closes the popover. Tooltip:
    Page Layout.
  - **View menu:** Single Page ⌃⌘1, Two Pages ⌃⌘2, Page Grid ⌃⌘3 (Ctrl+Shift+1–3 off macOS,
    where Ctrl+Alt+2 and 3 are the sidebar's), then Cover Page Alone and Right to Left as checked
    items. The macOS menu bar can't check items yet (rune-kit wish above), so they read as toggles.
  - **Zoom flows into it.** ⌘− and pinching in past the smallest zoom of 1 per row (fit page) go
    to 2, 4, 8, 16 per row; ⌘+ and pinching out come back through them to 1, then zoom on as now.
    Pinching scales the pages live and lands on the nearest count when the fingers lift, as
    Photos does. In the grid, a double click or Return on a page goes back to the layout before the
    grid, at that page.
- **Behaviour.**
  - **Anchoring:** every change keeps the page under the pointer (pinch, ⌘-wheel) or the current
    page (menu, keys, toolbar) where it is on screen, horizontally too, as zoom does now.
  - **Transitions:** the pages on screen move from their old place and size to their new one on
    one spring (`.35/0`, interruptible: another step retargets mid-flight); pages arriving fade in.
    Only what's on screen animates, through the pages' live offsets and scales, so a 1000-page
    document costs what one screen does. Previews stretch while moving; sharp tiles come when it
    settles. Reduce Motion: the change lands at once.
  - **Scrolling:** the axis rules of `fa6051f` and `fe83424` apply unchanged. The grid and a
    fitted spread scroll only down; a zoomed-in spread pans both ways, locking to an axis only
    when a gesture starts clearly along it. Page Up/Down and Space move a screen; Home and End go
    to the ends; in the grid the arrow keys move the current page by one cell.
  - **Selection and search:** text selection and links work in every layout. Search highlights
    draw on every page as now; in the grid the page holding the current hit is ringed in the
    accent, and Next/Previous move the ring.
  - **Thumbnails:** the grid and the sidebar's Pages share one page selection (click,
    ⌘-click, ⇧-click), so Rotate, Delete, Extract and the tools row act on pages picked in
    either. Reordering by drag stays in the sidebar for now.
  - **Persistence:** pages per row and the two options are saved per document in the session's
    tab entry, beside its page and zoom, and come back with it. The default is 1; launching in 1
    costs nothing new.
- **References.** Preview (Single/Two Pages and Show Cover in View), Acrobat (Page Display: Two
  Page, Show Cover Page in Two Page View), PDF Expert (one toolbar control for page layout),
  Skim (Two Pages and Book Mode), Photos (pinch through grid sizes, the anchor kept, double
  click to open).
- **Left out on purpose:** continuous column counts, mixed page sizes laid out as a masonry (pages
  of different sizes sit centred in their cells), horizontal paging, and reordering in the grid.

## Split view (as built; for the design agent's review)

Two panes in the frame, side by side (or stacked from the split's menu), each with a header:

- **Header**, 28 pt, `bg_base`, with the toolbar's insets (6 pt at the ends, the words at 12 pt
  where the toolbar's first icon starts): the document's title (`small_medium`, truncated), its
  page `12 / 340` in tabular figures (ghost-muted, small; a click turns it into the go-to-page
  field, as the toolbar's does), and × at the end, shown while the pointer is over the header. The focused pane's header
  has a 2 pt `border_focus` line under it and `text_base` words; the other's a 1 pt
  `border_base` line and `text_muted` words. While split, the toolbar has no page number.
- **The unfocused pane's pages are never dimmed**: dimming would alter the very colours being
  compared. Focus shows in the header's line and words only.
- **Divider**: a 1 pt line in `border_base` (the accent at 40% while synced) with an 8 pt
  grip over it (`ResizeColumn` / `ResizeRow`); double-click halves the room. The sync button
  sits on it halfway down: the small icon button, 20 pt in `bg_base` with `radius.sm` corners, a
  1 pt `border_base` edge and a 12 pt link icon, in a 28 pt hit area; `icon_accent` while
  synced, `icon_faint` and broken while not (or while ⌥ is held); its tooltip says how far ahead
  a side is.
- **Chooser** (the new pane): "Open in Split View" over the other tabs and This Document as
  sidebar rows (the first highlighted; arrows and Return), then the empty window's own content.
- **Narrow** (under 2 × 280 pt + the line): the focused pane alone, its header with a small
  "1 of 2" button that switches.
- **Tabs**: the two tabs side by side, the unfocused one with the hover background (no group
  drawing yet).
- **A tab dragged to the pages' outer third**: that half tints in the accent at 12% with "Open in
  Split View".

The design agent's review (2026-11-28) settled the header, the dimming and the sync button as
above. The split's commands are also in View ▸ Split View (Toggle Split View, Sync Scrolling,
Match Pages, Swap Sides, Stack Top and Bottom and Side by Side (the one for the other
arrangement enabled, since the menu bar can't retitle items), Separate Views, Close Pane,
Compare With…).

## Compare (as built; for the design agent's review)

On the split: old left (top), new right. The headers say Old and New in `text_faint` before the
title.

- **On the page**: deletions on the old side `coral` 9 at 30% with a 1 pt `coral` 11 strike;
  insertions on the new side `apple` 9 at 30% with a 1 pt underline in `apple` 11; changes
  both; moves `lilac` 9 at 25% with a dashed 1 pt `lilac` 11 edge; graphics, fields and
  annotations a 1.5 pt outline (coral old, apple new); a page only one side has a 3 pt rule
  down its leading edge and a 20 pt pill ("Only in New", "Not in New", "Moved"). The current
  change: 50% fill and a 2 pt edge (2.5 pt for outlines; a 2 pt ring round a whole page). Light
  scales in both appearances: the paper is white.
- **Change map**: a 20 pt strip at the new pane's right edge in place of its scroll bar, two 8 pt
  lanes (old, new) with 2 pt ticks in the theme's diff colours, page hairlines in
  `border_muted` where pages are 4 pt apart, the viewport as a box in `text_faint` at 15% (35%
  while dragged). Click or drag jumps, the wheel scrolls; resting 0.3 s on a tick shows a 220 pt
  card to its left (`bg_base`, 1 pt `border_base`, `radius.md`): "Page 51 · 1 change" in
  `small_medium` and the change in `small` `text_muted`.
- **Toolbar** (split, comparing): ↑ and ↓ (Previous and Next Change: ⌥⌘↑/⌥⌘↓, Shift+F7/F7) and
  "3 of 17" (or "Comparing…", "No differences") where the page number was.
- **Sidebar**: a Changes tab beside Pages and Outline, its counts at the top and a row per change
  (an icon by kind, the words, the page); a click goes there.
- **Progress**: a pill "Comparing… 40%" after 300 ms on large documents.

## Languages

The interface speaks 15 languages (`crates/i18n`, docs/decisions.md "Languages"): the system's
first one we have, or the one picked in Settings.

- **Settings ▸ General ▸ Language:** a button naming the choice ("System Default (Deutsch)", or
  a language), opening a menu of System Default and every language in its own name. A pick
  applies at once, without a restart: the next view, the menus (the macOS menu bar is sent
  again), Rune's own words (text fields' menus, the window's buttons) and the direction.
- **Right to left** (Arabic): the window lays out mirrored (`El::dir`): the tabs, the toolbar's
  groups, the sidebar on the right, dialogs, menus opening leftward. The pages don't: a PDF
  lays itself out, so the canvas stays as the file draws it, and so do page numbers and zoom.
- **Fonts:** none added. Text Inter lacks (CJK, Arabic, Devanagari) is the system's fallback
  through Rune's text stack, as it is for document names already.
- **Words drawn on the page** (a new bookmark's name, page number formats, Untitled) are in the
  interface's language, as Preview's are.
- **Shortcut hints** name keys as the language does off macOS (Strg in German).

## Menus and context menus

The native menu bar on macOS, every item `keys_first`, so the window's keys and fields keep
their chords and the menus only name them. Rune has no menu bar on Windows and Linux; there, as
OpenCode does, a menu button (≡) at the titlebar's leading edge opens File, Edit, View, Bookmarks
and Window as one pop-up with submenus, built from the same table as the menu bar (`menu::entries`), plus
the Edit basics and Quit (Exit on Windows) that macOS gets from Rune and its app menu. Nothing
has to be crammed into a context menu to be reachable.

| Menu | Items |
|---|---|
| File | Open… ⌘O, Close Tab ⌘W, Save as PDF…, Export ▸ Markdown…, Text… (`docs/export.md`), Print… ⌘P (the system's print panel; `docs/decisions.md`, Printing) |
| Edit | Rune's standard items (Undo … Select All), then Find ⌘F, Find Next ⌘G, Find Previous ⇧⌘G; Crop… ⌘K, Page Size… (`crop` branch) |
| View | Zoom In ⌘+, Zoom Out ⌘−, Fit Width ⌘0, Fit Page ⌥⌘0, Go to Page… ⌥⌘G, Back ⌘[, Forward ⌘] (⌥← and ⌥→ off macOS, as browsers there), Toggle Sidebar ⌘\, Pages ⌥⌘2, Outline ⌥⌘3 |
| Bookmarks | Add Bookmark ⌘D, Rename Bookmark, Delete Bookmark, Set Bookmark to Current View; Indent Bookmark, Outdent Bookmark; Generate Outline, Use Generated Outline, Discard Generated Outline (`outline` branch; between View and Window) |
| Window | Rune's standard items, then Next Tab ⌃Tab, Previous Tab ⌃⇧Tab |

Context menus are `Tx::popup_menu`: native on macOS and Windows; on Linux Rune hands the
request to the app (`App::on_popup_menu`) and rune-kit's `Menu::from_popup_menu` draws it. The
page's: Copy, Copy as Markdown, Select All, then Fit Width, Fit Page. A tab's: above. Copy as
Markdown is also in the Edit menu, after Copy.

## Keyboard shortcuts

One table: each command's entry in `menu.rs` carries its default on macOS, Windows and Linux
(`shortcuts::Keys`), and `shortcuts.rs` holds the user's changes, the chords the system keeps,
the few fixed keys, and matching a press to a command. The menu bar, the ≡ menu, every tooltip
(toolbar, tools row, markup row, sidebar switch, find card) and `keys::on_key` read it there, so
they can't disagree. A press matches by the character it types, as AppKit matches menu items.
`shortcuts::tests` checks that no two defaults collide on any platform and none takes a
reserved chord (Windows' defaults are checked there, by `Shortcut::parse_on`, until the port
lands).

| Action | macOS | Windows | Linux | Sources |
|---|---|---|---|---|
| Open | ⌘O | Ctrl+O | Ctrl+O | Apple, Sumatra, GNOME |
| Close Tab | ⌘W | Ctrl+W | Ctrl+W | Apple, Win, GNOME |
| Save, Save As | ⌘S, ⇧⌘S | Ctrl+S, Ctrl+Shift+S | Ctrl+S, Ctrl+Shift+S | Apple, Foxit, GNOME |
| Print | ⌘P | Ctrl+P | Ctrl+P | Apple, Sumatra, GNOME |
| Settings | ⌘, | Ctrl+, | Ctrl+, | Apple, GNOME |
| About | (menu) | (menu) | (menu) | Evince has none either |
| Quit | ⌘Q (app menu) | Alt+F4 (the system's) | Ctrl+Q | Apple, Win, GNOME |
| Undo, Redo | ⌘Z, ⇧⌘Z | Ctrl+Z, Ctrl+Y | Ctrl+Z, Ctrl+Shift+Z | Apple, Win, GNOME |
| Copy, Select All | ⌘C, ⌘A | Ctrl+C, Ctrl+A | Ctrl+C, Ctrl+A | all |
| Copy as Markdown | ⌥⌘C | Ctrl+Shift+C | Ctrl+Shift+C | none has one; free in Preview, Acrobat and Evince |
| Rotate Left, Right | ⌘L, ⌘R | Ctrl+Shift+−, Ctrl+Shift++ | Ctrl+←, Ctrl+→ | Preview; Acrobat, Foxit, Sumatra; Evince |
| Crop | ⌘K | Ctrl+K | Ctrl+K | Preview (no convention elsewhere) |
| Find | ⌘F | Ctrl+F | Ctrl+F | all |
| Find Next, Previous | ⌘G, ⇧⌘G | F3, Shift+F3 | Ctrl+G, Ctrl+Shift+G | Apple; Acrobat, Sumatra; GNOME, Evince |
| Go to Page | ⌥⌘G | Ctrl+Shift+N | Ctrl+L | Preview; Acrobat; Evince |
| Zoom In, Out | ⌘+, ⌘− | Ctrl++, Ctrl+− | Ctrl++, Ctrl+− | all |
| Fit Width | ⌘0 | Ctrl+2 | Ctrl+0 | the default zoom here, so Safari's and GNOME's "actual size" key; Acrobat, Sumatra |
| Fit Page | ⌥⌘0 | Ctrl+0 | Ctrl+Alt+0 | Acrobat, Sumatra (Preview's ⌘9 is the last tab here, as Safari) |
| Single Page, Two Pages, Page Grid | ⌃⌘1–3 | Ctrl+6–8 | Ctrl+Shift+1–3 | Sumatra (Preview's ⌘1–3 are tabs here, as Safari) |
| Back, Forward | ⌘[, ⌘] | Alt+←, Alt+→ | Alt+←, Alt+→ | Preview, Safari; Win; GNOME, KDE |
| Sidebar | ⌥⌘1 | F4 | F9 | Preview; Foxit; GNOME, Evince |
| Sidebar's pages, outline | ⌥⌘2, ⌥⌘3 | —, F12 | Ctrl+Alt+2, Ctrl+Alt+3 | Preview; Sumatra |
| Markup | ⇧⌘A | Ctrl+Shift+A | F6 | Preview; Okular's annotation bar |
| Tools row | ⌥⌘T | F8 | F8 | Preview's toolbar; Sumatra's |
| Add Bookmark | ⌘D | Ctrl+D | Ctrl+D | Preview, Safari, GNOME, Evince |
| Next, Previous Tab | ⌃⇥, ⌃⇧⇥ | Ctrl+Tab, Ctrl+Shift+Tab | the same | Safari, Win, Acrobat |
| Tab 1–8, last (fixed) | ⌘1–9 | Alt+1–9 | Ctrl+1–9 | Safari; Sumatra (Ctrl+digits zoom and lay out there); browsers |
| First, last page (fixed) | Home, End, ⌘↑, ⌘↓ | Home, End, Ctrl+Home, Ctrl+End | the same | Safari; Win, Acrobat; GNOME, Evince |
| Page up, down (fixed) | PgUp, PgDn, ⇧Space, Space | the same | the same | all |

Not commands yet, kept free for them: Reopen Tab (⇧⌘T, Ctrl+Shift+T; Safari, browsers), Full
Screen (⌃⌘F, which Rune's window already does; F11 elsewhere; Apple, Win, Evince), Presentation
(⇧⌘F as Preview's Slideshow; F5; Sumatra, Evince), markup's tools (⌃⌘H, ⌃⌘U, ⌃⌘S, ⌃⌘N as
Preview; Alt+1–7 as Okular).

**What changed, and why** (the defaults agents had picked as they went):

- **Off macOS, rotate was Ctrl+L and Ctrl+R.** Ctrl+R is Reload on Windows, GNOME and KDE;
  Ctrl+L is full screen in Acrobat and Foxit and Go to Page in Evince.
- **Off macOS, Go to Page, Fit Page, the sidebar's panels and Tools were Ctrl+Alt chords.** On
  Windows Ctrl+Alt is AltGr, which types characters on most non-US layouts; Ubuntu keeps
  Ctrl+Alt+T for its terminal. Linux keeps Ctrl+Alt+2, 3 and 0 (AltGr is its own key there).
- **The sidebar was ⌘\\.** \\ needs ⌥ or AltGr on German, French, Nordic and other layouts; Preview
  uses ⌥⌘1, GNOME F9.
- **Markup was Ctrl+Shift+A on Linux**, GNOME's and KDE's Deselect All.
- **Windows' own:** Redo Ctrl+Y, Find Next F3, zoom and layouts as Acrobat and Sumatra.
- **Missing:** Ctrl+Q on Linux, Ctrl+Home and Ctrl+End, ⌘↑ and ⌘↓.
- **Scattered:** `keys.rs` matched every chord again by hand, five files built keycaps as
  strings, the tools row showed raw accelerators (`mod+l`), and ⌘T was a hidden second Open.

**Reserved:** `shortcuts::RESERVED` (Apple's list and HIG: ⌘H, ⌘M, ⌘Q, ⌘Space, ⌘Tab, ⌘\`, ⌥⌘Esc,
⇧⌘3–5, ⌃Space, ⌃⌘F, …; Windows: Alt+Tab, Alt+F4, Alt+Space, Ctrl+Esc, Ctrl+Shift+Esc, F10, any
Win chord; GNOME's HIG and Ubuntu: Alt+F4–F8, Alt+Space, Ctrl+Alt+T, Ctrl+Alt+arrows, F10, any
Super chord). Settings refuses them and names who has them.

**Other layouts:** since macOS 12 AppKit remaps a menu item's equivalent that the layout can't
type, keeping pairs paired (`allowsAutomaticKeyEquivalentLocalization`, on by default; Rune
leaves it): on German QWERTZ Back and Forward become ⌘Ö and ⌘Ä, as in Safari and Preview. The
menu items are `keys_first`, so a press our handler doesn't recognise reaches them. Apple asks
apps that let people change shortcuts to turn the remapping off and handle layouts themselves;
we keep it, since it's what Safari does for the same keys, and Settings records the character a
key types. Tooltips still say ⌘[ there (a Rune wish below). Defaults otherwise use letters,
digits, F-keys and arrows, which every layout types, and `+`/`−`, which AppKit leaves alone.

**Settings ▸ Keyboard Shortcuts:** every command by menu, searchable by name, menu or keys. Click
a chord (or Tab to it and press Space) and type the new one: Esc cancels, ⌫ clears; a key
without ⌘, ⌃ or ⌥ (Ctrl or Alt) is refused unless it's an F-key; a reserved chord is refused
with who has it; another command's offers Swap or Cancel. Reset per command and Reset All. It
applies at once: the key handler, tooltips and the ≡ menu read the table, and the macOS menu bar
is set again (`AppHandle::set_menu`). Saved per platform under `shortcuts.<platform>` in the
app's prefs, only what differs from the default; read the first time a shortcut is asked for,
which the first view's tooltips already do (no extra file). On macOS the Edit basics and Quit
are AppKit's standard items: they show, greyed, and don't change.

## Motion

Deadbolt's rule (`docs/app.md` there): changes are immediate; motion only where something
actually moves. Hover has no fade. The sidebar, the find bar, the go-to field and the empty
state appear and go at once: the window's body is `instant_changes`, because Rune springs
layout in a commit a key or click starts, and a sidebar sliding open resized the pages, laying
them out and syncing their tiles on every frame of the half-second slide (as it did before
this design). Tabs keep `TabStrip`'s own reorder glide. Scrolling and pinching are the viewer's
(`live_offset`, `live_scale`), untouched. Nothing animates while you read, so a still page
draws no frames.

## What it costs

Measured on Rune `601102fc` against `main` before this design (macOS, M5 Max; 20 interleaved
launches of `progit.pdf` at load 25–30, `scripts/launch.sh`'s marks):

- **To the first page on screen:** unchanged, 98.1 ms against 99.2 ms (medians; quartiles
  95–115 and 96–102).
- **The menu bar:** about 1 ms more in AppKit's window creation (31.6 against 30.5 ms without
  it), inside the spread.
- **The theme's kit:** 0.6–1.9 ms to parse its tokens, 0.15 ms more for the other appearance,
  on a thread `main` starts while AppKit does; the first view finds it ready (0.00 ms).
- **The first view:** 0.14 ms to build, 0.1 ms more than before (icon buttons, tooltips,
  shadows); the first frame builds and encodes no slower. The first page renders for the
  viewport the window lays out (`the_viewport_guess_is_the_layout`).
- **Memory:** an empty window +2–3 MB (59–60 → 62 MB footprint: the theme's parsed tokens,
  which `rune-theme-opencode` keeps); with a document open no more (410–424 MB against 414–445).
- **Binary:** +0.7 MB (the theme's tokens and icons, the menus). No fonts.

## Wanted from rune-kit

- **Baked theme tokens.** `rune_theme_opencode::kit` parses 92 KB of JSON at run time and keeps
  the parsed document for good (the 2 MB above). Tokens resolved at build time, or the document
  dropped once both kits exist, would make the theme free.
- **A find bar.** OpenCode's card lives in its code view crate; this app rebuilt it from parts
  (field, count, previous, next, close, pinned card). A rune-kit `FindBar` would keep the two
  identical.
- **An edited tab.** `TabItemStatus` has no "edited" state; the editor borrows `Unread`'s dot
  with its words changed. An `Edited` status whose dot turns into the close button on hover, as
  editors draw it, would say what it is.
- **Pop-up menus off macOS and Windows without plumbing.** Linux needs app state, an
  `App::on_popup_menu` hook and an overlay layer in the view for `Menu::from_popup_menu`; Rune
  drawing the kit's menu itself would make `Tx::popup_menu` one call everywhere.
- **Reordering several items at once.** `Reorder` works only through `SidebarRow` and moves one
  row; page thumbnails move a whole selection, so the editor drags them itself. A multi-item
  `Reorder` for any element would replace that drag.
- **Scroll bars for an app's own camera.** rune-kit's `ScrollBar` follows only a Rune scroll
  view (`El::scroll`); the pages are a camera the app moves (`live_offset`), so the viewer draws
  display-only thumbs. A `ScrollBar` fed the offset, content and view sizes as live values,
  with its drag and track presses, would replace them.
- **Buttons that leave focus alone on a click.** `Button` and `IconButton` take keyboard focus
  when clicked; macOS buttons don't. The app adds `El::preserve_focus_on_press(true)` to each
  built button; a builder option, or that as the kit's default on macOS, would do it once.
- **The drawn menu (`Menu::from_popup_menu`, Linux):** shortcuts as keycaps (`Ctrl+Shift+G`, not
  the accelerator string `ctrl+shift+g`), and submenus as wide as their longest label and
  shortcut (Edit's "Find Previous" is cut short).
- **Icons the tools row borrows:** a counter-clockwise rotate (the row mirrors the clockwise one),
  a stamp (`outline-text` stands in), page numbers (`bullet-list`), insert pages (`folder-add-left`)
  and a tools glyph (`grid-plus`); a printer, which the theme lacks, is drawn in `tools.rs`.
- **Dragging between two containers.** `Reorder` moves a row within its list; the tools row's
  customiser needs a tile dragged from a grid into a row and back, a ghost left in the slot and a
  remove zone, so `tools.rs` tracks the drag and its drop zones itself. A drag-and-drop source
  and target pair (a payload, targets that open a gap) would replace it.
- **The key a menu item ends up with.** AppKit remaps ⌘[ to ⌘Ö on German layouts, but Rune
  can't read that back, so tooltips name ⌘[. `Shortcut::menu_keycaps` following the remap
  (or a way to turn it off per item) would keep them true.
- **Overflow in `Toolbar`.** rune-kit's `Toolbar` clips; the tools row works out its own ⋯. A
  toolbar that moves what doesn't fit into a ⋯ menu would do it for every app.
- **An up chevron** in the theme's icons (it has down, left and right); the find bar draws one.
- **Menu items that follow state** (Show Outline / Hide Outline, checks) without the app calling
  `AppHandle::set_menu` on every change: the bar says Toggle Outline for now.
