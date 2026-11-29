/* The C interface to the reader core: generated from crates/ffi/src by cbindgen
   (cargo run -p reader-ffi --example header); don't edit.

   Threads: every call may block (opening reads the file, a render rasterises); make them off the
   main thread, except the cheap getters on a result (counts, arrays, strings) and
   reader_cancel_cancel, which only sets a flag. A document is safe to use from several threads at
   once (renders of different tiles in parallel are the intended use); closing it must come after
   every other call on it has returned. Results (text, search, outline, links) are immutable and
   may be read from any thread until freed.

   Memory: every pointer a result hands out stays valid until that result is freed. Strings are
   UTF-8, not NUL-terminated, as offsets and lengths into the result's string bytes. Nothing the
   caller passes in is kept after the call returns.

   Errors: a call that can fail returns a ReaderStatus; on failure reader_last_error() gives an
   English message for logs, valid on that thread until its next failing call. No panic crosses
   this interface: one inside a call is READER_STATUS_INTERNAL.

   Coordinates: page space is points (1/72 inch) from the displayed page's top-left, y down, the
   page's rotation applied. A render's pixels are page space times scale. */


#ifndef READER_H
#define READER_H

#include <stdarg.h>
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>
#include <stdlib.h>

/**
 * The interface's version: bumped when a call or a record changes, so an app can check the
 * library it loaded is the one it was built against.
 */
#define READER_ABI_VERSION 2

/**
 * Don't draw annotation appearances (form fields, stamps): a render flag.
 */
#define READER_RENDER_NO_ANNOTATIONS 1

/**
 * Opaque RGBX instead of premultiplied RGBA: the same bytes over a page (drawn on white, every
 * pixel's alpha is 255), and white, not transparent, past the page's edge. Android's
 * `ARGB_8888` `Bitmap` with `setHasAlpha(false)`. A render flag.
 */
#define READER_RENDER_RGBX 2

/**
 * Opaque BGRX: blue, green, red, 255 in memory (32-bit little-endian, the alpha skipped: iOS's
 * `noneSkipFirst | byteOrder32Little`, Core Animation's native format), white past the page's
 * edge. A render flag; not with READER_RENDER_RGBX.
 */
#define READER_RENDER_BGRX 4

/**
 * The render stopped at its budget (a hostile or absurdly heavy page) and shows what was drawn
 * until then: a flag a render reports.
 */
#define READER_RENDERED_TRUNCATED 1

/**
 * Every pixel of the tile is the same (blank paper, a margin): its colour is the first pixel's,
 * so an app can show that colour and let go of the pixels. A flag a render reports.
 */
#define READER_RENDERED_SOLID 2

/**
 * The file asks to be shown two pages side by side (`/PageLayout` `TwoPageLeft`, `TwoPageRight`,
 * `TwoColumnLeft` or `TwoColumnRight`): reader_page_hints.
 */
#define READER_HINT_TWO_PAGES 1

/**
 * Side by side, the first page alone (a cover: `TwoPageRight`, `TwoColumnRight`), as the desktop
 * pairs spreads.
 */
#define READER_HINT_COVER_ALONE 2

/**
 * Its pages are read right to left (`/ViewerPreferences /Direction /R2L`): a spread's first page
 * on the right.
 */
#define READER_HINT_RIGHT_TO_LEFT 4

/**
 * reader_page_sizes: read every page's size (a long document: from a worker), not the quick
 * layout.
 */
#define READER_PAGE_SIZES_EXACT 1

/**
 * Search flags.
 */
#define READER_SEARCH_CASE_SENSITIVE 1

#define READER_SEARCH_WHOLE_WORD 2

/**
 * "cafe" finds "café".
 */
#define READER_SEARCH_IGNORE_DIACRITICS 4

/**
 * The query is a regular expression (Rust's `regex` syntax).
 */
#define READER_SEARCH_REGEX 8

/**
 * Selection granularities: a caret between characters, a word, a line.
 */
#define READER_SELECT_CHAR 0

#define READER_SELECT_WORD 1

#define READER_SELECT_LINE 2

/**
 * The ends of a selection, for reader_selection_move: the start (a handle before the text) and
 * the end.
 */
#define READER_SELECTION_START 0

#define READER_SELECTION_END 1

/**
 * Trim levels (reader_trim). MODERATE: memory is getting low (Android's TRIM_MEMORY_RUNNING_LOW):
 * let go of what isn't for the pages drawn last. ALL: memory is short or the app is out of
 * sight (a memory warning on iOS; TRIM_MEMORY_RUNNING_CRITICAL, UI_HIDDEN and above): let go of
 * every cache, rebuilt as pages are drawn again.
 */
#define READER_TRIM_MODERATE 1

#define READER_TRIM_ALL 2

/**
 * ANDROID_BITMAP_FORMAT_RGBA_8888: `Bitmap.Config.ARGB_8888`, R, G, B, A in memory.
 */
#define RGBA_8888 1

/**
 * What a call did.
 */
typedef enum ReaderStatus {
  READER_STATUS_OK = 0,
  /**
   * A null pointer, a buffer too small for what was asked, a scale or size out of range, a bad
   * regular expression.
   */
  READER_STATUS_INVALID_ARGUMENT = 1,
  /**
   * Reading the file failed.
   */
  READER_STATUS_IO = 2,
  /**
   * Not a PDF the engine can read.
   */
  READER_STATUS_INVALID_PDF = 3,
  /**
   * Encrypted in a way the engine can't decrypt (for a password to ask for, see
   * PASSWORD_NEEDED and PASSWORD_WRONG).
   */
  READER_STATUS_ENCRYPTED = 4,
  READER_STATUS_PAGE_OUT_OF_RANGE = 5,
  READER_STATUS_CANCELLED = 6,
  READER_STATUS_RENDER_FAILED = 7,
  READER_STATUS_UNSUPPORTED = 8,
  /**
   * A bug: a panic caught at the boundary (the message says where).
   */
  READER_STATUS_INTERNAL = 9,
  /**
   * The document opens only with a password, and none was given: ask for one and open again.
   */
  READER_STATUS_PASSWORD_NEEDED = 10,
  /**
   * The password given doesn't open the document.
   */
  READER_STATUS_PASSWORD_WRONG = 11,
} ReaderStatus;

/**
 * A flag to stop renders and searches the caller no longer needs. Opaque.
 */
typedef struct ReaderCancel ReaderCancel;

/**
 * An open document. Opaque.
 */
typedef struct ReaderDocument ReaderDocument;

/**
 * A page's links. Opaque.
 */
typedef struct ReaderLinks ReaderLinks;

/**
 * A document's outline. Opaque.
 */
typedef struct ReaderOutline ReaderOutline;

/**
 * Search results. Opaque.
 */
typedef struct ReaderSearch ReaderSearch;

/**
 * A selection of a document's text, from a caret on one page to one on another: core's model
 * (`reader_core::Selection`), as the desktop's. Opaque; calls on it may come from any thread
 * (one at a time is what a gesture makes; they're serialised anyway).
 */
typedef struct ReaderSelection ReaderSelection;

/**
 * A string a call made (a selection's text). Opaque.
 */
typedef struct ReaderString ReaderString;

/**
 * A page's text. Opaque.
 */
typedef struct ReaderText ReaderText;

typedef struct ReaderSize {
  float width;
  float height;
} ReaderSize;

/**
 * A character of a page's text and its glyph box: `quad` is four corners in page space, x then y
 * each, from the glyph's top-left clockwise (top-right, bottom-right, bottom-left), so a turned
 * or skewed glyph is boxed exactly. Characters are in reading order; selection works on their
 * indices.
 */
typedef struct ReaderChar {
  /**
   * A Unicode scalar value.
   */
  uint32_t codepoint;
  /**
   * The line it's on (an index into the lines).
   */
  uint32_t line;
  float quad[8];
} ReaderChar;

/**
 * `x0, y0` top-left, `x1, y1` bottom-right, page space.
 */
typedef struct ReaderRect {
  float x0;
  float y0;
  float x1;
  float y1;
} ReaderRect;

/**
 * A run of characters (a line or a word): `first` and `count` index the characters.
 */
typedef struct ReaderSpan {
  uint32_t first;
  uint32_t count;
  struct ReaderRect bbox;
  /**
   * Lines: 1 for right-to-left. Words: 0.
   */
  uint32_t rtl;
} ReaderSpan;

/**
 * A search hit: characters `start..end` of page `page`'s text, highlighted by `rect_count`
 * rectangles from `first_rect` (one per line).
 */
typedef struct ReaderHit {
  uint32_t page;
  uint32_t start;
  uint32_t end;
  uint32_t first_rect;
  uint32_t rect_count;
} ReaderHit;

/**
 * An outline entry, depth first: `depth` 0 at the top. `page` is 0-based, -1 when it goes
 * nowhere in the document; `top` is the destination's top in page space, NaN when it names none.
 */
typedef struct ReaderOutlineItem {
  uint32_t title_offset;
  uint32_t title_len;
  int32_t page;
  float top;
  uint32_t depth;
  /**
   * 1 when the file shows it with its children open.
   */
  uint32_t open;
} ReaderOutlineItem;

/**
 * A link: its area, and a page (0-based, with `top` or NaN) or a URI (`page` -1, `uri_len` > 0)
 * as the file gives it; callers decide what they open.
 */
typedef struct ReaderLink {
  struct ReaderRect rect;
  int32_t page;
  float top;
  uint32_t uri_offset;
  uint32_t uri_len;
} ReaderLink;

/**
 * Where a selection runs: from character `start_index` of page `start_page` to before
 * `end_index` of `end_page` (carets, as the text's character indices).
 */
typedef struct ReaderSelectionRange {
  uint32_t start_page;
  uint32_t start_index;
  uint32_t end_page;
  uint32_t end_index;
} ReaderSelectionRange;

#ifdef __cplusplus
extern "C" {
#endif // __cplusplus

/**
 * The interface's version ([`READER_ABI_VERSION`] the library was built with).
 */
uint32_t reader_abi_version(void);

/**
 * The message of this thread's last failed call (empty if none): English, for logs.
 */
const char *reader_last_error(void);

/**
 * Open the PDF at `path` (UTF-8), with `password_len` bytes of UTF-8 `password` (null: none;
 * read during the call only, never copied, so the caller wipes its own). Files up to 4 MiB are
 * read, bigger ones mapped. A protected document fails with READER_STATUS_PASSWORD_NEEDED (no
 * password, or an empty one) or READER_STATUS_PASSWORD_WRONG: ask, and open again.
 */
enum ReaderStatus reader_open_path(const char *path,
                                   const uint8_t *password,
                                   size_t password_len,
                                   struct ReaderDocument **document);

/**
 * Open a PDF from `len` bytes (copied), with a password as reader_open_path's.
 */
enum ReaderStatus reader_open_bytes(const uint8_t *data,
                                    size_t len,
                                    const uint8_t *password,
                                    size_t password_len,
                                    struct ReaderDocument **document);

/**
 * Open the PDF an open file descriptor reads (Android's content:// documents, through
 * `ParcelFileDescriptor`), with a password as reader_open_path's, as it opens a path:
 * files up to 4 MiB are read, bigger ones mapped, so a large document isn't copied. The
 * descriptor is duplicated, so the caller may close its own once this returns; the file is read
 * from its start (the duplicate shares the descriptor's offset, which may move).
 * READER_STATUS_UNSUPPORTED where there are no file descriptors (Windows).
 */
enum ReaderStatus reader_open_fd(int fd,
                                 const uint8_t *password,
                                 size_t password_len,
                                 struct ReaderDocument **document);

/**
 * Close a document (null does nothing), after every other call on it has returned.
 */
void reader_close(struct ReaderDocument *document);

/**
 * Pages in the document (0 for null).
 */
uint32_t reader_page_count(const struct ReaderDocument *document);

/**
 * Page `page`'s size in points, as displayed (its rotation applied).
 */
enum ReaderStatus reader_page_size(const struct ReaderDocument *document,
                                   uint32_t page,
                                   struct ReaderSize *size);

/**
 * How the file asks to be laid out (READER_HINT_* flags; 0 for none, or a null document): the
 * desktop's defaults for spreads, which the reader may change.
 */
uint32_t reader_page_hints(const struct ReaderDocument *document);

/**
 * Every page's size, in points as displayed, into `sizes` (room for `capacity`, at least the
 * page count) in one call. Quick by default: a long document (over 500 pages) whose sizes
 * aren't known yet gives every page the first page's size except `exact_pages` (`exact_count`
 * of them, may be null: the pages shown first), read one by one, in a millisecond, with
 * `exact` 0; lay out with them, then call again from a worker with READER_PAGE_SIZES_EXACT,
 * which reads every page (30-40 ms for 10,000) and gives `exact` 1.
 */
enum ReaderStatus reader_page_sizes(const struct ReaderDocument *document,
                                    uint32_t flags,
                                    const uint32_t *exact_pages,
                                    size_t exact_count,
                                    struct ReaderSize *sizes,
                                    size_t capacity,
                                    uint32_t *exact);

/**
 * A new cancel flag (free it with reader_cancel_free).
 */
struct ReaderCancel *reader_cancel_new(void);

/**
 * Stop the renders and searches given this flag (they return READER_STATUS_CANCELLED). Cheap,
 * from any thread.
 */
void reader_cancel_cancel(const struct ReaderCancel *cancel);

void reader_cancel_free(struct ReaderCancel *cancel);

/**
 * Render the `width` × `height` tile at `x, y` of page `page`'s pixel grid at `scale` (pixels
 * per point) into `pixels`: RGBA, 8 bits a channel, premultiplied alpha (or READER_RENDER_RGBX
 * or BGRX, opaque), rows `stride` bytes apart (any; a multiple of 64 suits the platforms'
 * graphics best), `capacity` bytes in all. The page is drawn on opaque white; what of the tile
 * lies past the page's edge is cleared to transparent (white, opaque formats). The padding at
 * the end of each row may be written. `cancel` may be null; `flags` are READER_RENDER_*;
 * `rendered` (may be null) gets READER_RENDERED_* flags (SOLID: show the first pixel's colour).
 * Tiles of one document render in parallel from several threads.
 */
enum ReaderStatus reader_render(const struct ReaderDocument *document,
                                uint32_t page,
                                float scale,
                                uint32_t x,
                                uint32_t y,
                                uint32_t width,
                                uint32_t height,
                                uint8_t *pixels,
                                size_t stride,
                                size_t capacity,
                                const struct ReaderCancel *cancel,
                                uint32_t flags,
                                uint32_t *rendered);

/**
 * Render page `page` whole, scaled to fit `max_width` × `max_height` pixels, into `pixels` (as
 * reader_render's), its size in `width` and `height`.
 */
enum ReaderStatus reader_thumbnail(const struct ReaderDocument *document,
                                   uint32_t page,
                                   uint32_t max_width,
                                   uint32_t max_height,
                                   uint8_t *pixels,
                                   size_t stride,
                                   size_t capacity,
                                   const struct ReaderCancel *cancel,
                                   uint32_t *width,
                                   uint32_t *height);

/**
 * Page `page`'s text: its characters with glyph boxes, lines and words (free it with
 * reader_text_free).
 */
enum ReaderStatus reader_text_open(const struct ReaderDocument *document,
                                   uint32_t page,
                                   struct ReaderText **text);

const struct ReaderChar *reader_text_chars(const struct ReaderText *text, size_t *count);

const struct ReaderSpan *reader_text_lines(const struct ReaderText *text, size_t *count);

const struct ReaderSpan *reader_text_words(const struct ReaderText *text, size_t *count);

/**
 * The page's whole text, lines joined by newlines (it doesn't index like the characters: for a
 * selection's text use reader_text_range).
 */
const uint8_t *reader_text_utf8(const struct ReaderText *text, size_t *len);

/**
 * The text of characters `start..end` (a selection), as copying it gives (lines joined, a word
 * split by a hyphen at a line's end joined up): written into `buf` up to `capacity` bytes; the
 * whole text's length in bytes is returned, so a caller can ask again with room enough.
 */
size_t reader_text_range(const struct ReaderText *text,
                         size_t start,
                         size_t end,
                         uint8_t *buf,
                         size_t capacity);

void reader_text_free(struct ReaderText *text);

/**
 * Find `query` (UTF-8) on pages `first_page` to `first_page + page_count` (clamped to the
 * document), at most `max_hits` hits (0: no limit), with READER_SEARCH_* `flags`. Search a long
 * document a range at a time to show hits as they come; `cancel` (may be null) stops it.
 */
enum ReaderStatus reader_search(const struct ReaderDocument *document,
                                const char *query,
                                uint32_t flags,
                                uint32_t first_page,
                                uint32_t page_count,
                                uint32_t max_hits,
                                const struct ReaderCancel *cancel,
                                struct ReaderSearch **search);

const struct ReaderHit *reader_search_hits(const struct ReaderSearch *search, size_t *count);

const struct ReaderRect *reader_search_rects(const struct ReaderSearch *search, size_t *count);

void reader_search_free(struct ReaderSearch *search);

/**
 * The document's outline (bookmarks), depth first (free it with reader_outline_free).
 */
enum ReaderStatus reader_outline_open(const struct ReaderDocument *document,
                                      struct ReaderOutline **outline);

const struct ReaderOutlineItem *reader_outline_items(const struct ReaderOutline *outline,
                                                     size_t *count);

/**
 * The bytes the items' titles are offsets into.
 */
const uint8_t *reader_outline_strings(const struct ReaderOutline *outline, size_t *len);

void reader_outline_free(struct ReaderOutline *outline);

/**
 * Page `page`'s links (free them with reader_links_free).
 */
enum ReaderStatus reader_links_open(const struct ReaderDocument *document,
                                    uint32_t page,
                                    struct ReaderLinks **links);

const struct ReaderLink *reader_links_items(const struct ReaderLinks *links, size_t *count);

/**
 * The bytes the links' URIs are offsets into.
 */
const uint8_t *reader_links_strings(const struct ReaderLinks *links, size_t *len);

void reader_links_free(struct ReaderLinks *links);

/**
 * Bound what the core keeps between calls to about `bytes`, for every document together:
 * recorded pages (display lists, replayed for each tile) up to half of it, each document's
 * search text up to a quarter (documents opened before included), and each rendering thread's
 * glyph bitmaps a sixteenth. Size it from what the system leaves the app
 * (`os_proc_available_memory()` on iOS, the memory class on Android): the desktop keeps 256 MB of
 * recorded pages, a reading view on a phone needs far less. Cheap, any thread.
 */
void reader_set_memory_budget(size_t bytes);

/**
 * Let go of cached memory (READER_TRIM_*): call it from Android's `onTrimMemory` and on iOS's
 * memory warning. What goes is made again as pages are drawn, at some cost to the next frames.
 * Any thread; it doesn't wait for renders running meanwhile (they let go of theirs as they end).
 */
void reader_trim(uint32_t level);

/**
 * An empty selection of `document`'s text (free it with reader_selection_free; it may outlive
 * the document's handle).
 */
enum ReaderStatus reader_selection_new(const struct ReaderDocument *document,
                                       struct ReaderSelection **selection);

void reader_selection_free(struct ReaderSelection *selection);

/**
 * Start the selection at the point `x, y` (page space) of page `page`: with READER_SELECT_CHAR
 * an empty selection at the caret nearest it, which reader_selection_extend grows (a press and
 * drag); with WORD or LINE the word or line under it (a long press, a double or triple tap), or
 * nothing when no text is there.
 */
enum ReaderStatus reader_selection_start(struct ReaderSelection *selection,
                                         uint32_t page,
                                         float x,
                                         float y,
                                         uint32_t granularity);

/**
 * Move the selection's moving end (where the gesture is now) to the caret nearest `x, y` of page
 * `page`, any page, snapped to words or lines as it started. No selection: nothing.
 */
enum ReaderStatus reader_selection_extend(struct ReaderSelection *selection,
                                          uint32_t page,
                                          float x,
                                          float y);

/**
 * Move one end of the selection (READER_SELECTION_START or END: a handle dragged) to the caret
 * nearest `x, y` of page `page`, the other end staying; dragged past it, the ends swap.
 */
enum ReaderStatus reader_selection_move(struct ReaderSelection *selection,
                                        uint32_t end,
                                        uint32_t page,
                                        float x,
                                        float y);

/**
 * Select the whole document.
 */
enum ReaderStatus reader_selection_all(struct ReaderSelection *selection);

void reader_selection_clear(struct ReaderSelection *selection);

/**
 * Where the selection runs, in `range`: 1 when it covers any text, else 0.
 */
uint32_t reader_selection_range(const struct ReaderSelection *selection,
                                struct ReaderSelectionRange *range);

/**
 * The selection's highlight on pages `first_page` to `first_page + page_count` (those in view),
 * read as search results: one hit per page with any of it, characters `start..end` there, and a
 * rectangle per line (free it with reader_search_free).
 */
enum ReaderStatus reader_selection_rects(const struct ReaderSelection *selection,
                                         uint32_t first_page,
                                         uint32_t page_count,
                                         struct ReaderSearch **rects);

/**
 * The selected text as copying gives it (lines joined by newlines, a word split by a hyphen at a
 * line's end joined up, pages joined by a newline), in `text` (free it with reader_string_free).
 * A whole book's selection reads every page: off the main thread.
 */
enum ReaderStatus reader_selection_text(const struct ReaderSelection *selection,
                                        struct ReaderString **text);

/**
 * A string's UTF-8 bytes (not NUL-terminated), valid until it's freed.
 */
const uint8_t *reader_string_utf8(const struct ReaderString *string, size_t *len);

void reader_string_free(struct ReaderString *string);

#ifdef __cplusplus
}  // extern "C"
#endif  // __cplusplus

#endif  /* READER_H */
