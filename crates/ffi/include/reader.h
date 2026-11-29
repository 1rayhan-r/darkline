/* The C interface to the reader core: generated from crates/ffi/src by cbindgen
   (cargo run -p derringer-ffi --example header); don't edit.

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
#define READER_ABI_VERSION 1

/**
 * Don't draw annotation appearances (form fields, stamps): a render flag.
 */
#define READER_RENDER_NO_ANNOTATIONS 1

/**
 * The render stopped at its budget (a hostile or absurdly heavy page) and shows what was drawn
 * until then: a flag a render reports.
 */
#define READER_RENDERED_TRUNCATED 1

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
   * The password is missing or wrong.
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
 * Open the PDF at `path` (UTF-8), with `password` (null: none). The file is mapped and read as
 * pages are asked for.
 */
enum ReaderStatus reader_open_path(const char *path,
                                   const char *password,
                                   struct ReaderDocument **document);

/**
 * Open a PDF from `len` bytes (copied), with `password` (null: none).
 */
enum ReaderStatus reader_open_bytes(const uint8_t *data,
                                    size_t len,
                                    const char *password,
                                    struct ReaderDocument **document);

/**
 * Open the PDF an open file descriptor reads (Android's content:// documents, through
 * `ParcelFileDescriptor`), with `password` (null: none), as reader_open_path opens a path:
 * files up to 4 MiB are read, bigger ones mapped, so a large document isn't copied. The
 * descriptor is duplicated, so the caller may close its own once this returns; the file is read
 * from its start (the duplicate shares the descriptor's offset, which may move).
 * READER_STATUS_UNSUPPORTED where there are no file descriptors (Windows).
 */
enum ReaderStatus reader_open_fd(int fd, const char *password, struct ReaderDocument **document);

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
 * per point) into `pixels`: RGBA, 8 bits a channel, premultiplied alpha, rows `stride` bytes
 * apart, `capacity` bytes in all. The page is drawn on opaque white; what of the tile lies past
 * the page's edge is cleared to transparent. `cancel` may be null; `flags` are READER_RENDER_*;
 * `rendered` (may be null) gets READER_RENDERED_* flags. Tiles of one document render in
 * parallel from several threads.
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

#ifdef __cplusplus
}  // extern "C"
#endif  // __cplusplus

#endif  /* READER_H */
