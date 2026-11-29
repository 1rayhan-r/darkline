// The mobile apps' words, from crates/i18n/locales (en.ftl's mobile-* messages and their
// translations), made by scripts/mobile-strings.sh with Localizable.xcstrings; don't edit.

import Foundation

enum Strings {
    /// The language the app shows (its per-app setting, else the system's): plurals and numbers
    /// follow it, not the region's locale.
    private static let locale = Locale(identifier: Bundle.main.preferredLocalizations.first ?? "en")

    /// Android, the home screen's button that opens the system's file picker.
    static var openFile: String { NSLocalizedString("mobile-open-file", comment: "") }
    /// Both apps, the home screen with no recent documents: its title.
    static var emptyTitle: String { NSLocalizedString("mobile-empty-title", comment: "") }
    /// Android, under that title.
    static var emptyBody: String { NSLocalizedString("mobile-empty-body", comment: "") }
    /// iOS, under that title.
    static var homeHint: String { NSLocalizedString("mobile-home-hint", comment: "") }
    /// iOS, the home screen's button and its + button: opens the system's file picker.
    static var openAPdf: String { NSLocalizedString("mobile-open-a-pdf", comment: "") }
    /// Android, a recent document's line under its name: the page it was left on.
    static func recentMeta(_ page: Int, _ count: Int) -> String {
        String(format: NSLocalizedString("mobile-recent-meta", comment: ""), locale: locale, page, count)
    }
    /// iOS, a recent document's line under its name: how many pages it has.
    static func pageCount(_ count: Int) -> String {
        String(format: NSLocalizedString("mobile-page-count", comment: ""), locale: locale, count)
    }
    /// Android, when a recent document was opened less than a minute ago.
    static var justNow: String { NSLocalizedString("mobile-just-now", comment: "") }
    /// Both apps, a recent document's menu item.
    static var removeRecent: String { NSLocalizedString("mobile-remove-recent", comment: "") }
    /// Both apps, the button that opens a menu of more actions (screen reader).
    static var more: String { NSLocalizedString("mobile-more", comment: "") }
    /// Android, the button that goes back (screen reader).
    static var back: String { NSLocalizedString("mobile-back", comment: "") }
    /// Android, the reader's search button.
    static var search: String { NSLocalizedString("mobile-search", comment: "") }
    /// Android, the search field's hint.
    static var searchHint: String { NSLocalizedString("mobile-search-hint", comment: "") }
    /// iOS, the search field's hint.
    static var findInDocument: String { NSLocalizedString("mobile-find-in-document", comment: "") }
    /// Android, the button that closes the search bar (screen reader).
    static var closeSearch: String { NSLocalizedString("mobile-close-search", comment: "") }
    /// Both apps, the button that goes to the previous search hit (screen reader).
    static var previousMatch: String { NSLocalizedString("mobile-previous-match", comment: "") }
    /// Both apps, the button that goes to the next search hit (screen reader).
    static var nextMatch: String { NSLocalizedString("mobile-next-match", comment: "") }
    /// Both apps, which search hit is shown, of how many ("3 of 12").
    static func matchCount(_ current: Int, _ count: Int) -> String {
        String(format: NSLocalizedString("mobile-match-count", comment: ""), locale: locale, current, count)
    }
    /// Both apps, when a search found nothing.
    static var noMatches: String { NSLocalizedString("mobile-no-matches", comment: "") }
    /// Android, while a search runs.
    static var searching: String { NSLocalizedString("mobile-searching", comment: "") }
    /// iOS, while a search runs.
    static var finding: String { NSLocalizedString("mobile-finding", comment: "") }
    /// Both apps, the sheet with the document's outline and page thumbnails, and its button.
    static var contents: String { NSLocalizedString("mobile-contents", comment: "") }
    /// Both apps, the page thumbnails (a tab of that sheet on Android, a sheet of its own on iOS).
    static var pages: String { NSLocalizedString("mobile-pages", comment: "") }
    /// Both apps, the tab of the contents sheet with the document's outline.
    static var outline: String { NSLocalizedString("mobile-outline", comment: "") }
    /// Both apps, the page indicator over the pages ("12 / 340").
    static func pageOf(_ page: Int, _ count: Int) -> String {
        String(format: NSLocalizedString("mobile-page-of", comment: ""), locale: locale, page, count)
    }
    /// Both apps, a page's name for a screen reader; iOS's page indicator ("Page 12 of 340").
    static func pageOfCount(_ page: Int, _ count: Int) -> String {
        String(format: NSLocalizedString("mobile-page-of-count", comment: ""), locale: locale, page, count)
    }
    /// Both apps, a page thumbnail's name for a screen reader.
    static func page(_ page: Int) -> String {
        String(format: NSLocalizedString("mobile-page", comment: ""), locale: locale, page)
    }
    /// Both apps, the menu item and dialog title that jump to a page by its number.
    static var goToPage: String { NSLocalizedString("mobile-go-to-page", comment: "") }
    /// Both apps, that dialog's button.
    static var go: String { NSLocalizedString("mobile-go", comment: "") }
    /// Both apps, a dialog's button that closes it doing nothing.
    static var cancel: String { NSLocalizedString("mobile-cancel", comment: "") }
    /// Both apps, a sheet's button that closes it; on Android also a note's or text box's dialog's button that keeps its words, and the selected annotation's bar's close button.
    static var done: String { NSLocalizedString("mobile-done", comment: "") }
    /// Both apps, the button that dismisses an alert.
    static var ok: String { NSLocalizedString("mobile-ok", comment: "") }
    /// Both apps, the Go to page field's hint.
    static func pageNumber(_ count: Int) -> String {
        String(format: NSLocalizedString("mobile-page-number", comment: ""), locale: locale, count)
    }
    /// Both apps, the button that shares the document with another app.
    static var share: String { NSLocalizedString("mobile-share", comment: "") }
    /// iOS, the menu over selected text: copies it.
    static var copy: String { NSLocalizedString("mobile-copy", comment: "") }
    /// iOS, the home screen while a document opens; $name is its file name.
    static func opening(_ name: String) -> String {
        String(format: NSLocalizedString("mobile-opening", comment: ""), locale: locale, name)
    }
    /// Android, the title of the screen shown when a document can't be opened; $name is its file name.
    static func cantOpen(_ name: String) -> String {
        String(format: NSLocalizedString("mobile-cant-open", comment: ""), locale: locale, name)
    }
    /// Android, under that title; $reason is one sentence saying why (without its full stop).
    static func cantOpenBody(_ reason: String) -> String {
        String(format: NSLocalizedString("mobile-cant-open-body", comment: ""), locale: locale, reason)
    }
    /// Android, that screen's button.
    static var openAnother: String { NSLocalizedString("mobile-open-another", comment: "") }
    /// Android, why a document can't be opened: the file it came from isn't there any more.
    static var gone: String { NSLocalizedString("mobile-gone", comment: "") }
    /// Android, the name shown for a document whose file name isn't known.
    static var document: String { NSLocalizedString("mobile-document", comment: "") }
    /// iOS, the title of the alert when a document can't be opened.
    static var cantOpenDocument: String { NSLocalizedString("mobile-cant-open-document", comment: "") }
    /// iOS, that alert's text; $name is the file name and $reason one sentence saying why.
    static func couldntOpen(_ name: String, _ reason: String) -> String {
        String(format: NSLocalizedString("mobile-couldnt-open", comment: ""), locale: locale, name, reason)
    }
    /// iOS, why a document can't be opened: it's protected by a password.
    static var errorEncrypted: String { NSLocalizedString("mobile-error-encrypted", comment: "") }
    /// Both apps, why a document can't be opened: reading the file failed.
    static var errorIo: String { NSLocalizedString("mobile-error-io", comment: "") }
    /// Both apps, why a document can't be opened: it isn't a PDF, or it's damaged beyond reading.
    static var errorInvalid: String { NSLocalizedString("mobile-error-invalid", comment: "") }
    /// Both apps, why a document can't be opened, for anything else; $error is a technical reason in English from the PDF engine; keep it as it is.
    static func errorOther(_ error: String) -> String {
        String(format: NSLocalizedString("mobile-error-other", comment: ""), locale: locale, error)
    }
    /// Both apps, the title of the prompt for a protected document's password; $name is its file name.
    static func passwordTitle(_ name: String) -> String {
        String(format: NSLocalizedString("mobile-password-title", comment: ""), locale: locale, name)
    }
    /// Both apps, under that title.
    static var passwordBody: String { NSLocalizedString("mobile-password-body", comment: "") }
    /// Both apps, the prompt's password field.
    static var password: String { NSLocalizedString("mobile-password", comment: "") }
    /// Both apps, under the field when Open is pressed with nothing typed.
    static var passwordEmpty: String { NSLocalizedString("mobile-password-empty", comment: "") }
    /// Both apps, under the field when the password typed didn't open the document.
    static var passwordWrong: String { NSLocalizedString("mobile-password-wrong", comment: "") }
    /// Both apps, the prompt's button that opens the document with the password typed.
    static var open: String { NSLocalizedString("mobile-open", comment: "") }
    /// Android, Home's menu item that opens the system's setting for the app's own language (Android 13 and up).
    static var language: String { NSLocalizedString("mobile-language", comment: "") }
    /// Both apps, the reader's More menu, a switch: darkens the pages (and what's around them) without changing their colours.
    static var dimPages: String { NSLocalizedString("mobile-dim-pages", comment: "") }
    /// Both apps, the list of a search's matches, each with the words around it: its title, and on iOS the search bar's button that opens it.
    static var matches: String { NSLocalizedString("mobile-matches", comment: "") }
    /// Android, what the screen reader says for the match count ("3 of 12"), which opens that sheet.
    static var showMatches: String { NSLocalizedString("mobile-show-matches", comment: "") }
    /// Android, the reader's More menu, its first line: where the open file is, a folder's name or the app it came from ("From Download", "From Chrome").
    static func from(_ place: String) -> String {
        String(format: NSLocalizedString("mobile-from", comment: ""), locale: locale, place)
    }
    /// Android, the reader's More menu: shows the open file's folder in the Files app (or the downloads list).
    static var openLocation: String { NSLocalizedString("mobile-open-location", comment: "") }
    /// Android, the reader's More menu: prints the document as it is, through the system's print panel.
    static var print: String { NSLocalizedString("mobile-print", comment: "") }
    /// Android, an action the screen reader offers on the pages: goes to the next page.
    static var nextPage: String { NSLocalizedString("mobile-next-page", comment: "") }
    /// Android, an action the screen reader offers on the pages: goes to the previous page.
    static var previousPage: String { NSLocalizedString("mobile-previous-page", comment: "") }
    /// Both apps, the reader's menu: zooms so each whole page fits the screen.
    static var fitPage: String { NSLocalizedString("mobile-fit-page", comment: "") }
    /// Both apps, the reader's menu: zooms so the pages fill the screen's width.
    static var fitWidth: String { NSLocalizedString("mobile-fit-width", comment: "") }
    /// Android, the button on the screen shown when a document's file is gone (moved, deleted, or no longer readable): opens the file picker to find it again.
    static var chooseAgain: String { NSLocalizedString("mobile-choose-again", comment: "") }
    /// Android, the button on the screen shown when reading a document's file failed: tries to open it again.
    static var tryAgain: String { NSLocalizedString("mobile-try-again", comment: "") }
    /// iOS, why a document can't be opened: its file isn't where it was any more.
    static var moved: String { NSLocalizedString("mobile-moved", comment: "") }
    /// iOS (iPad), the menu bar's Edit menu: shows the search field.
    static var find: String { NSLocalizedString("mobile-find", comment: "") }
    /// iOS (iPad), the menu bar's Edit menu: goes to the next match.
    static var findNext: String { NSLocalizedString("mobile-find-next", comment: "") }
    /// iOS (iPad), the menu bar's Edit menu: goes to the previous match.
    static var findPrevious: String { NSLocalizedString("mobile-find-previous", comment: "") }
    /// iOS (iPad), the menu bar's View menu.
    static var zoomIn: String { NSLocalizedString("mobile-zoom-in", comment: "") }
    /// iOS (iPad), the menu bar's View menu.
    static var zoomOut: String { NSLocalizedString("mobile-zoom-out", comment: "") }
    /// iOS (iPad), the button that shows the sidebar of thumbnails and outline.
    static var showSidebar: String { NSLocalizedString("mobile-show-sidebar", comment: "") }
    /// iOS (iPad), the same button while the sidebar shows: hides it.
    static var hideSidebar: String { NSLocalizedString("mobile-hide-sidebar", comment: "") }
    /// iOS (iPad), a recent document's menu item: opens it in a window of its own.
    static var openInNewWindow: String { NSLocalizedString("mobile-open-in-new-window", comment: "") }
    /// iOS, the menu over selected text: shows the dictionary's entry for it (Apple's “Look Up”).
    static var lookUp: String { NSLocalizedString("mobile-look-up", comment: "") }
    /// iOS, the menu over selected text: selects the whole document's text.
    static var selectAll: String { NSLocalizedString("mobile-select-all", comment: "") }
    /// iOS, a link on a page, as a screen reader names it when no text is under it.
    static func linkToPage(_ page: Int) -> String {
        String(format: NSLocalizedString("mobile-link-to-page", comment: ""), locale: locale, page)
    }
    /// iOS, a link to a website, as a screen reader names it when no text is under it; $site is the site's name.
    static func linkToSite(_ site: String) -> String {
        String(format: NSLocalizedString("mobile-link-to-site", comment: ""), locale: locale, site)
    }
    /// iOS, the reader's More menu: prints the document as it is.
    static var printDialog: String { NSLocalizedString("mobile-print-dialog", comment: "") }
    /// iOS, the reader's More menu: copies all the text of the page in view.
    static var copyPageText: String { NSLocalizedString("mobile-copy-page-text", comment: "") }
    /// iOS, the reader's More menu: opens the Files app where the document is (Apple's Files app).
    static var showInFiles: String { NSLocalizedString("mobile-show-in-files", comment: "") }
    /// iOS, the reader's More menu, a line saying where the document is; $folder is its folder's name.
    static func inFolder(_ folder: String) -> String {
        String(format: NSLocalizedString("mobile-in-folder", comment: ""), locale: locale, folder)
    }
    /// iOS, what a screen reader says when a search ends: how many matches it found.
    static func matchTotal(_ count: Int) -> String {
        String(format: NSLocalizedString("mobile-match-total", comment: ""), locale: locale, count)
    }
    /// iOS, the button of the alert when a document can't be found or read any more: opens the file picker to choose it again.
    static var openFromFiles: String { NSLocalizedString("mobile-open-from-files", comment: "") }
    /// iOS, why a document can't be opened: the app or place it came from no longer lets this app read it.
    static var noAccess: String { NSLocalizedString("mobile-no-access", comment: "") }
    /// iOS, why a document can't be opened: it's damaged or isn't a PDF.
    static var damaged: String { NSLocalizedString("mobile-damaged", comment: "") }
    /// Android, the reader's top bar button: shows or hides the markup bar (highlight, ink, notes, shapes).
    static var markup: String { NSLocalizedString("mobile-markup", comment: "") }
    /// Android, the text selection's menu and the markup bar: highlights the selected text.
    static var highlight: String { NSLocalizedString("mobile-highlight", comment: "") }
    /// Android, the text selection's menu: underlines the selected text.
    static var underline: String { NSLocalizedString("mobile-underline", comment: "") }
    /// Android, the text selection's menu: strikes the selected text through.
    static var strikeThrough: String { NSLocalizedString("mobile-strike-through", comment: "") }
    /// Android, a markup bar tool: freehand drawing with a pen or a finger.
    static var ink: String { NSLocalizedString("mobile-ink", comment: "") }
    /// Android, a markup bar tool: a note on the page; also the note's dialog title.
    static var note: String { NSLocalizedString("mobile-note", comment: "") }
    /// Android, a markup bar tool: draws a rectangle.
    static var rectangle: String { NSLocalizedString("mobile-rectangle", comment: "") }
    /// Android, a markup bar tool: draws an arrow.
    static var arrow: String { NSLocalizedString("mobile-arrow", comment: "") }
    /// Android, a markup bar tool: text typed onto the page in a box; also its dialog's title.
    static var textBox: String { NSLocalizedString("mobile-text-box", comment: "") }
    /// Android, under a text box's field when its letters can't be written in the box's font (non-Latin scripts).
    static var textUnsupported: String { NSLocalizedString("mobile-text-unsupported", comment: "") }
    /// Android, the markup bar's and a selected annotation's colour button (screen reader), and its menu's name.
    static var colour: String { NSLocalizedString("mobile-colour", comment: "") }
    /// Android, an annotation colour (screen reader, the colour menu).
    static var colourYellow: String { NSLocalizedString("mobile-colour-yellow", comment: "") }
    /// Android, an annotation colour.
    static var colourGreen: String { NSLocalizedString("mobile-colour-green", comment: "") }
    /// Android, an annotation colour.
    static var colourBlue: String { NSLocalizedString("mobile-colour-blue", comment: "") }
    /// Android, an annotation colour.
    static var colourPurple: String { NSLocalizedString("mobile-colour-purple", comment: "") }
    /// Android, an annotation colour.
    static var colourRed: String { NSLocalizedString("mobile-colour-red", comment: "") }
    /// Android, an annotation colour.
    static var colourBlack: String { NSLocalizedString("mobile-colour-black", comment: "") }
    /// Android, the markup bar: undoes the last change.
    static var undo: String { NSLocalizedString("mobile-undo", comment: "") }
    /// Android, the markup bar: does the undone change again.
    static var redo: String { NSLocalizedString("mobile-redo", comment: "") }
    /// Android, a selected note's or text box's button: changes its words.
    static var editText: String { NSLocalizedString("mobile-edit-text", comment: "") }
    /// Android, a selected annotation's button: removes it.
    static var delete: String { NSLocalizedString("mobile-delete", comment: "") }
    /// Android, the reader's More menu: saves the changes into the file.
    static var save: String { NSLocalizedString("mobile-save", comment: "") }
    /// Android, the reader's More menu: saves the document with its changes as a new file (the system asks where).
    static var saveCopy: String { NSLocalizedString("mobile-save-copy", comment: "") }
    /// Android, the dot after a document's name while it has unsaved changes (screen reader; one word).
    static var edited: String { NSLocalizedString("mobile-edited", comment: "") }
    /// Android, a dialog after a save failed; $name is the document's name.
    static func saveFailed(_ name: String) -> String {
        String(format: NSLocalizedString("mobile-save-failed", comment: ""), locale: locale, name)
    }
    /// Android, that dialog's text.
    static var saveFailedAbout: String { NSLocalizedString("mobile-save-failed-about", comment: "") }
    /// Android, the banner over the pages when the app closed before the last changes to this document were saved.
    static var recoveryBanner: String { NSLocalizedString("mobile-recovery-banner", comment: "") }
    /// Android, the recovery banner's button: brings those changes back, unsaved.
    static var restore: String { NSLocalizedString("mobile-restore", comment: "") }
    /// Android, the recovery banner's button: throws those changes away.
    static var discard: String { NSLocalizedString("mobile-discard", comment: "") }
}
