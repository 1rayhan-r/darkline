import Foundation

/// The interface's words: one accessor a message of crates/i18n/locales/en.ftl, named after its id
/// (as crates/i18n's `t` is), read from Localizable.xcstrings, which is generated from the locale
/// files. iOS picks the language: the system's, or the one set for the app in Settings.
enum T {
    // Shared with the desktop.
    static var cancel: String { t("cancel") }
    static var copy: String { t("copy") }
    static var done: String { t("done") }
    static var find: String { t("find") }
    static var findMenu: String { t("find-menu") }
    static var findNext: String { t("find-next") }
    static var findPrevious: String { t("find-previous") }
    static var findNoMatches: String { t("find-no-matches") }
    static var fitWidth: String { t("fit-width") }
    static var nextMatch: String { t("next-match") }
    static var openAPdf: String { t("open-a-pdf") }
    static var outline: String { t("outline") }
    static func pageN(_ n: Int) -> String { f("page-n", n) }
    static var pages: String { t("pages") }
    static var password: String { t("password") }
    static var passwordNeeded: String { t("password-needed") }
    static var passwordOpen: String { t("password-open") }
    static func passwordProtected(_ name: String) -> String { f("password-protected", name) }
    static var passwordProtectedAbout: String { t("password-protected-about") }
    static var passwordWrong: String { t("password-wrong") }
    static var previousMatch: String { t("previous-match") }
    static var selectAll: String { t("select-all") }
    static var zoomIn: String { t("zoom-in") }
    static var zoomOut: String { t("zoom-out") }

    // The phone and tablet app's own (en.ftl, "The iOS app").
    static func cantOpen(_ name: String) -> String { f("mobile-cant-open", name) }
    static var errorEncrypted: String { t("mobile-error-encrypted") }
    static func errorInternal(_ error: String) -> String { f("mobile-error-internal", error) }
    static var errorNotPdf: String { t("mobile-error-not-pdf") }
    static var errorRead: String { t("mobile-error-read") }
    static var finding: String { t("mobile-finding") }
    static var hideSidebar: String { t("mobile-hide-sidebar") }
    static func linkToPage(_ page: Int) -> String { f("mobile-link-to-page", page) }
    static func linkToSite(_ site: String) -> String { f("mobile-link-to-site", site) }
    static var lookUp: String { t("mobile-look-up") }
    static func matchOf(_ current: Int, _ count: Int) -> String { f("mobile-match-of", current, count) }
    static var moved: String { t("mobile-moved") }
    static var nextPage: String { t("mobile-next-page") }
    static var noDocuments: String { t("mobile-no-documents") }
    static var noDocumentsAbout: String { t("mobile-no-documents-about") }
    static var ok: String { t("mobile-ok") }
    static var openInNewWindow: String { t("mobile-open-in-new-window") }
    static func opening(_ name: String) -> String { f("mobile-opening", name) }
    static func pageOf(_ page: Int, _ count: Int) -> String { f("mobile-page-of", page, count) }
    static func pageOfShort(_ page: Int, _ count: Int) -> String { f("mobile-page-of-short", page, count) }
    static var previousPage: String { t("mobile-previous-page") }
    static func recentPages(_ count: Int) -> String { f("mobile-recent-pages", count) }
    static var removeFromRecent: String { t("mobile-remove-from-recent") }
    static var share: String { t("mobile-share") }
    static var showSidebar: String { t("mobile-show-sidebar") }

    private static func t(_ id: String) -> String { Bundle.main.localizedString(forKey: id, value: nil, table: nil) }

    /// A message with placeables, in the catalog as a format (plural variations select on its number).
    private static func f(_ id: String, _ args: any CVarArg...) -> String {
        String(format: t(id), locale: .current, arguments: args)
    }
}
