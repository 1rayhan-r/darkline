import ReaderFFI
import SwiftUI
import UIKit

/// A line of the page's text being changed (Edit text): the run (none: no text there), its text as
/// typed, and what the fonts can do with it, checked as it's typed.
@MainActor
@Observable
final class TextEditEntry {
    let page: Int
    let run: DocumentEdit.TextRun?
    var text: String
    /// The standard font setting the characters the run's font lacks, and how many it sets.
    var standIn: String?
    var substituted = 0
    /// Characters typed that no font has: the text can't be set.
    var refused = 0
    /// Why the text couldn't be set (a failure other than the fonts).
    var problem: String?
    var working = false

    init(page: Int, run: DocumentEdit.TextRun?) {
        self.page = page
        self.run = run
        text = run?.text ?? ""
    }

    /// The line can be changed (there's text, and the editor can change it).
    var editable: Bool { run != nil && run?.blocked == nil }
}

/// Edit text: the selected text's line changed where it is, with the keyboard. A text field over
/// the line, on paper that covers it, in the line's font and size, following scroll and zoom; as
/// it's typed the core says what it would do (a standard font standing in for letters the line's
/// font lacks, or a letter no font has), the bar under the pages saying so. Done sets it (one step
/// to undo); the field stays, as typed, until the page's tiles show the new text, then goes with
/// them in the same transaction: no blank, no double text.
@MainActor
final class TextEditor: NSObject, UITextFieldDelegate {
    private unowned let host: ReaderController
    private var session: ReaderSession { host.session }
    private var entry: TextEditEntry?
    private var box: UIView?
    private var field: UITextField?
    /// A line just set: its field stays until the page's revision `until` is drawn.
    private var leaving: [(page: Int, until: Int, box: UIView)] = []
    private var checking = false
    private var pendingCheck: String?

    init(host: ReaderController) {
        self.host = host
    }

    var isEditing: Bool { entry != nil }

    /// The line where the selection starts (`area`, its first line's, page points) of `page`, to
    /// change, the caret at its end; if it can't be changed, the bar says why until dismissed.
    func begin(page: Int, area: CGRect) {
        finish()
        guard let editing = session.editing else { return }
        editing.run({ $0.textRuns(page: page, touching: area).first }) { [weak self] r in
            guard let self, case let .success(run) = r else { return }
            let e = TextEditEntry(page: page, run: run)
            self.entry = e
            self.session.textEdit = e
            if e.editable { self.show(e) }
        }
    }

    private func show(_ e: TextEditEntry) {
        let box = UIView()
        box.backgroundColor = Palette.paper
        let f = UITextField()
        f.text = e.text
        f.textColor = .black
        f.tintColor = Palette.accent
        f.borderStyle = .none
        f.returnKeyType = .done
        f.autocorrectionType = .no
        f.delegate = self
        f.addTarget(self, action: #selector(changed), for: .editingChanged)
        box.addSubview(f)
        host.addOverPages(box)
        self.box = box
        field = f
        place()
        f.becomeFirstResponder()
        bringIntoView()
    }

    /// The line's font at `size`: the PDF's by its name if the phone has it, else the system's.
    private static func font(_ name: String, _ size: CGFloat) -> UIFont {
        UIFont(name: name, size: size) ?? UIFont(name: name.replacingOccurrences(of: ",", with: "-"), size: size) ?? .systemFont(ofSize: size)
    }

    /// Over the line, as wide as what's typed needs (the line's height, a little paper around it).
    func place() {
        guard let e = entry, let run = e.run, let box, let field else { return }
        let r = host.rectInScroll(run.rect, page: e.page)
        let k = r.width / max(run.rect.width, 1)
        let font = Self.font(run.font, max(run.size * k, 4))
        if field.font?.pointSize != font.pointSize { field.font = font }
        let typed = ((field.text ?? "") as NSString).size(withAttributes: [.font: font]).width
        let pad = 2 * k
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        box.frame = CGRect(x: r.minX - pad, y: r.minY - pad, width: max(r.width, typed + 2) + 2 * pad, height: r.height + 2 * pad)
        field.frame = box.bounds.insetBy(dx: pad, dy: pad)
        CATransaction.commit()
    }

    func bringIntoView() {
        guard let e = entry, let run = e.run else { return }
        host.reveal(run.rect, page: e.page)
    }

    @objc private func changed() {
        guard let e = entry else { return }
        e.text = field?.text ?? ""
        place()
        check(e.text)
    }

    /// What the fonts can do with `text`, the latest asked only (checks queue behind each other).
    private func check(_ text: String) {
        pendingCheck = text
        guard !checking, let e = entry, let index = e.run?.index, let editing = session.editing else { return }
        checking = true
        pendingCheck = nil
        let page = e.page, run = index
        editing.run({ $0.checkText(page: page, run: run, text) }) { [weak self] r in
            guard let self else { return }
            self.checking = false
            if case let .success(s?) = r, self.entry === e {
                e.standIn = s.substituted > 0 && !s.substitute.isEmpty ? s.substitute : nil
                e.substituted = s.substituted
                e.refused = s.refused
                e.problem = nil
            }
            if let next = self.pendingCheck { self.check(next) }
        }
    }

    func textFieldShouldReturn(_ textField: UITextField) -> Bool {
        finish()
        return false
    }

    /// Done: the text set if it changed (one step to undo); while a character can't be set it
    /// refuses, the bar saying why and the field staying. A line that can't be edited, or
    /// unchanged, just closes.
    func finish() {
        guard let e = entry, !e.working else { return }
        guard let r0 = e.run, e.editable, e.text != r0.text else { return close() }
        guard e.refused == 0 else { return }
        e.working = true
        let page = e.page, run = r0.index, text = e.text
        session.edit({ try $0.setText(page: page, run: run, text) }) { [weak self] r in
            guard let self else { return }
            e.working = false
            switch r {
            case .success: self.retire(until: self.session.revision(of: page))
            case .failure(is ReaderSession.RestoredFirst): break
            case let .failure(f as DocumentEdit.Failure) where f.status == READER_STATUS_UNSUPPORTED:
                e.refused = max(e.refused, 1)
            case .failure:
                e.problem = Strings.errorOther("")
            }
        }
    }

    /// Leaves without setting anything (Escape, the pages moving).
    func close() {
        field?.resignFirstResponder()
        box?.removeFromSuperview()
        box = nil
        field = nil
        entry = nil
        session.textEdit = nil
    }

    /// The text was set: the keyboard goes, the field stays until the page shows what was set.
    private func retire(until rev: Int) {
        guard let e = entry, let box else { return close() }
        field?.resignFirstResponder()
        field?.isUserInteractionEnabled = false
        leaving.append((e.page, rev, box))
        self.box = nil
        field = nil
        entry = nil
        session.textEdit = nil
        host.settleNow(e.page)
    }

    /// Page `page` settled at revision `rev`: the fields of lines set up to it go.
    func settled(page: Int, revision rev: Int) {
        leaving.removeAll { l in
            guard l.page == page, rev >= l.until else { return false }
            l.box.removeFromSuperview()
            return true
        }
    }

    /// The fields of lines just set follow the pages as they scroll and zoom.
    func placeLeaving() {
        for l in leaving { l.box.removeFromSuperview() }
        leaving = []
    }
}

/// Under the pages while a line's text is changed: a note on what the fonts do with what's typed
/// (quietly, a standard font standing in; in the danger colour, characters no font has), and Done.
/// The note keeps two lines while typing, so the bar doesn't grow as it changes. Text that can't
/// be changed says so, and why (the editor's reason, in English as on the desktop), until
/// dismissed.
struct TextEditBar: View {
    let entry: TextEditEntry
    let session: ReaderSession

    var body: some View {
        HStack(spacing: 8) {
            note
                .font(.footnote)
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(.leading, 16)
                .accessibilityAddTraits(.updatesFrequently)
            Button { session.surface?.finishTextEdit() } label: {
                // A try keeps the button's size, with a spinner for its label.
                ZStack {
                    Text(Strings.done).opacity(entry.working ? 0 : 1)
                    if entry.working { ProgressView() }
                }
            }
            .fontWeight(.semibold)
            .foregroundStyle(.primary)
            .frame(minWidth: 44, minHeight: 44)
            .padding(.horizontal, 10)
            .accessibilityIdentifier("text-done")
        }
        .padding(.vertical, 6)
        .padding(.trailing, 4)
        .barGlass(in: .rect(cornerRadius: 26))
        .padding(.horizontal, 8)
    }

    @ViewBuilder
    private var note: some View {
        if let run = entry.run, entry.editable {
            Group {
                if entry.refused > 0 {
                    Text(Strings.textCantSet(entry.refused, run.font)).foregroundStyle(.red)
                } else if let p = entry.problem {
                    Text(p).foregroundStyle(.red)
                } else if let other = entry.standIn {
                    Text(Strings.textSubstituted(entry.substituted, run.font, other)).foregroundStyle(.secondary)
                } else {
                    Text(verbatim: run.font).foregroundStyle(.secondary)
                }
            }
            .lineLimit(2, reservesSpace: true)
        } else {
            VStack(alignment: .leading, spacing: 2) {
                Label(Strings.textNotEditable, systemImage: "exclamationmark.circle")
                    .fontWeight(.semibold)
                if let why = entry.run?.blocked, !why.isEmpty { Text(verbatim: why).foregroundStyle(.secondary) }
            }
        }
    }
}
