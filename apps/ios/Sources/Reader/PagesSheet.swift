import SwiftUI
import UIKit

/// Every page as a thumbnail, the current one ringed, as a sheet (compact width); a tap goes there.
/// With an outline, the outline is a tab beside them, as in the iPad's sidebar. Select picks pages
/// for Rotate, Extract and Delete (the bar under them), and a long press drags one to reorder.
struct PagesSheet: View {
    @Bindable var session: ReaderSession
    @Environment(\.dismiss) private var dismiss
    @SceneStorage("sheet-outline") private var outlineShown = false

    var body: some View {
        NavigationStack {
            VStack(spacing: 0) {
                if !session.outline.isEmpty, !session.selectingPages {
                    Picker(selection: $outlineShown) {
                        Text(Strings.pages).tag(false)
                        Text(Strings.outline).tag(true)
                    } label: { EmptyView() }
                        .pickerStyle(.segmented)
                        .padding(.horizontal, 16)
                        .padding(.vertical, 8)
                }
                if outlineShown, !session.outline.isEmpty, !session.selectingPages {
                    OutlineList(session: session) {
                        session.go(to: $0)
                        dismiss()
                    }
                } else {
                    ThumbnailGrid(session: session, current: session.currentPage, selecting: session.selectingPages) { page in
                        session.go(to: .page(page, nil))
                        dismiss()
                    }
                    .ignoresSafeArea(edges: .bottom)
                }
            }
            .safeAreaInset(edge: .bottom) {
                if session.selectingPages, !session.selectedPages.isEmpty {
                    if session.sharePagesShown { SharePagesBar(session: session).padding(.bottom, 8) } else { PageActions(session: session).padding(.bottom, 8) }
                }
            }
            .navigationTitle(!session.selectingPages ? Strings.pages : session.selectedPages.isEmpty ? Strings.selectPages : Strings.pagesSelected(session.selectedPages.count))
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .topBarLeading) {
                    Button(Strings.close, systemImage: "xmark") { dismiss() }
                }
                // Share pages… is picking already.
                if !session.sharePagesShown {
                    ToolbarItem(placement: .topBarTrailing) { SelectButton(session: session) }
                }
            }
            .modifier(ExtractedMover(session: session))
            .sheet(item: $session.sharedPages, onDismiss: { session.pagesShared() }) { f in
                ShareFile(url: f.url) { session.sharedPages = nil }
                    .presentationDetents([.medium, .large])
                    .ignoresSafeArea()
            }
        }
        .presentationDetents([.medium, .large])
        // Opaque at either height: the outline's words never sit over the page showing through.
        .presentationBackground(Color(.systemBackground))
        // The reader stays usable above it at half height: its Undo, and the pages changing.
        .presentationBackgroundInteraction(.enabled(upThrough: .medium))
        .onDisappear {
            session.selectingPages = false
            session.sharePagesShown = false
        }
    }
}

/// Select, and Done while selecting: pages picked for their commands.
struct SelectButton: View {
    @Bindable var session: ReaderSession

    var body: some View {
        Button(session.selectingPages ? Strings.done : Strings.select) {
            var t = Transaction()
            t.disablesAnimations = true
            withTransaction(t) { session.selectingPages.toggle() }
        }
        .fontWeight(session.selectingPages ? .semibold : .regular)
        .accessibilityIdentifier("select-pages")
    }
}

/// The selected pages' commands, under the thumbnails: Rotate (a quarter turn clockwise), Extract
/// (a new PDF, put where the reader picks), Delete, in the danger colour (with every page picked it
/// says a document keeps a page), and More: Rotate left, Duplicate pages and Insert blank page (after
/// the last one picked). Each is one step to undo.
struct PageActions: View {
    let session: ReaderSession

    var body: some View {
        let pages = session.selectedPages.sorted()
        HStack(spacing: 0) {
            BarButton(Strings.rotate, "rotate.right") { session.rotatePages(pages, by: 90) }
            BarButton(Strings.extract, "doc.badge.arrow.up") { session.extractPages(pages) }
            Button { session.deletePages(pages) } label: { BarLabel(Strings.delete, "trash", danger: true) }
            Menu {
                Button(Strings.rotateLeft, systemImage: "rotate.left") { session.rotatePages(pages, by: -90) }
                Button(Strings.duplicatePages, systemImage: "plus.square.on.square") { session.duplicatePages(pages) }
                Button(Strings.insertBlankPage, systemImage: "doc.badge.plus") { session.insertBlankPage() }
            } label: {
                BarLabel(Strings.more, "ellipsis.circle")
            }
            .menuOrder(.fixed)
            .accessibilityIdentifier("pages-more")
        }
        .padding(.horizontal, 6)
        .frame(height: ToolBar.height)
        .contentShape(.capsule)
        .barGlass(in: .capsule)
        .padding(.horizontal, 16)
    }
}

/// Extract's new file, offered to put where the reader picks.
struct ExtractedMover: ViewModifier {
    @Bindable var session: ReaderSession

    func body(content: Content) -> some View {
        content.fileMover(isPresented: Binding(get: { session.extracted != nil }, set: { if !$0 { session.extracted = nil } }), file: session.extracted) { _ in }
    }
}

/// The thumbnails; `current` (the page the reader is on) is ringed and kept in view. Selecting,
/// a tap picks pages instead of going there.
struct ThumbnailGrid: UIViewControllerRepresentable {
    let session: ReaderSession
    let current: Int
    var selecting = false
    let pick: (Int) -> Void
    func makeUIViewController(context: Context) -> ThumbnailController { ThumbnailController(session: session, pick: pick) }
    func updateUIViewController(_ c: ThumbnailController, context: Context) {
        c.setCurrent(current)
        c.setSelecting(selecting)
    }
}

@MainActor
final class ThumbnailController: UICollectionViewController {
    private let session: ReaderSession
    private let pick: (Int) -> Void
    private let store = TileStore(budget: 24 << 20, workers: 2, name: "thumbnails")
    private var current: Int
    private static let width: CGFloat = 104

    init(session: ReaderSession, pick: @escaping (Int) -> Void) {
        self.session = session
        self.pick = pick
        current = session.currentPage
        let layout = UICollectionViewFlowLayout()
        layout.itemSize = CGSize(width: Self.width, height: Self.width * 1.414 + 24)
        layout.minimumInteritemSpacing = 12
        layout.minimumLineSpacing = 16
        layout.sectionInset = UIEdgeInsets(top: 16, left: 16, bottom: 24, right: 16)
        super.init(collectionViewLayout: layout)
    }

    required init?(coder: NSCoder) { fatalError() }

    deinit { store.shutdown() }

    override func viewDidLoad() {
        super.viewDidLoad()
        collectionView.backgroundColor = .clear
        collectionView.allowsMultipleSelectionDuringEditing = true
        collectionView.allowsFocus = true
        collectionView.register(ThumbnailCell.self, forCellWithReuseIdentifier: "t")
        store.onReady = { [weak self] batch in
            guard let self else { return }
            for (key, image) in batch where key.rev == self.session.revision(of: key.page) {
                (self.collectionView.cellForItem(at: IndexPath(item: key.page, section: 0)) as? ThumbnailCell)?.set(image, page: key.page)
            }
        }
        NotificationCenter.default.addObserver(self, selector: #selector(redrawn(_:)), name: .pagesRedrawn, object: session)
        NotificationCenter.default.addObserver(self, selector: #selector(trim), name: UIApplication.didReceiveMemoryWarningNotification, object: nil)
        NotificationCenter.default.addObserver(self, selector: #selector(trim), name: UIApplication.didEnterBackgroundNotification, object: nil)
    }

    /// An edit redrew pages: those on screen are rendered again, each showing its old image until
    /// the new one is in.
    @objc private func redrawn(_ n: Notification) {
        guard let pages = n.userInfo?["pages"] as? Set<Int> else { return }
        if n.userInfo?["moved"] as? Bool == true {
            // Pages added, removed, turned or reordered: every thumbnail made again, those on screen
            // keeping their images until the new ones are in; the selection as the session has it.
            // The same number of pages (turned, reordered): the cells on screen made again in place
            // (a reload as a dragged thumbnail lands would be lost).
            reloading = true
            if collectionView.numberOfItems(inSection: 0) == session.document.pageCount {
                collectionView.reconfigureItems(at: collectionView.indexPathsForVisibleItems)
            } else {
                collectionView.reloadData()
            }
            collectionView.layoutIfNeeded()
            reloading = false
            for ip in collectionView.indexPathsForSelectedItems ?? [] where !session.selectedPages.contains(ip.item) {
                collectionView.deselectItem(at: ip, animated: false)
            }
            for p in session.selectedPages where p < session.document.pageCount {
                collectionView.selectItem(at: IndexPath(item: p, section: 0), animated: false, scrollPosition: [])
            }
            return
        }
        for ip in collectionView.indexPathsForVisibleItems where pages.contains(ip.item) { request(ip.item) }
    }

    /// The thumbnails are being made again after pages moved (cells keep what they show till then).
    private var reloading = false

    /// Select on or off: a tap picks pages (and a long press drags one to reorder).
    func setSelecting(_ on: Bool) {
        guard isViewLoaded, isEditing != on else { return }
        isEditing = on
        if !on { for ip in collectionView.indexPathsForSelectedItems ?? [] { collectionView.deselectItem(at: ip, animated: false) } }
        for case let cell as ThumbnailCell in collectionView.visibleCells { cell.setSelecting(on) }
    }

    /// Only the thumbnails on screen stay.
    @objc private func trim() {
        let shown = Set(collectionView.indexPathsForVisibleItems.map { TileStore.Key(page: $0.item, level: TileStore.preview, x: 0, y: 0) })
        store.purge { shown.contains($0) }
    }

    /// Rings `page` instead, and scrolls to it, at once, if it's out of view.
    func setCurrent(_ page: Int) {
        guard page != current, isViewLoaded else { return }
        let old = current
        current = page
        for ip in collectionView.indexPathsForVisibleItems where ip.item == old || ip.item == page {
            (collectionView.cellForItem(at: ip) as? ThumbnailCell)?.setCurrent(ip.item == page)
        }
        let ip = IndexPath(item: page, section: 0)
        if let cell = collectionView.cellForItem(at: ip), collectionView.bounds.inset(by: collectionView.adjustedContentInset).contains(cell.frame) { return }
        collectionView.scrollToItem(at: ip, at: .centeredVertically, animated: false)
    }

    override func viewWillAppear(_ animated: Bool) {
        super.viewWillAppear(animated)
        collectionView.layoutIfNeeded()
        collectionView.scrollToItem(at: IndexPath(item: session.currentPage, section: 0), at: .centeredVertically, animated: false)
    }

    override func collectionView(_ cv: UICollectionView, numberOfItemsInSection section: Int) -> Int { session.document.pageCount }

    override func collectionView(_ cv: UICollectionView, cellForItemAt ip: IndexPath) -> UICollectionViewCell {
        let cell = cv.dequeueReusableCell(withReuseIdentifier: "t", for: ip) as! ThumbnailCell
        let page = ip.item
        let size = session.sizes[page]
        let fit = min(Self.width / size.width, Self.width * 1.414 / size.height)
        cell.show(page: page, size: CGSize(width: size.width * fit, height: size.height * fit), current: page == current, keepImage: reloading)
        cell.setSelecting(cv.isEditing)
        if let image = store.cached(Tiles.previewKey(page, rev: session.revision(of: page))) {
            cell.set(image, page: page)
        } else {
            request(page)
        }
        return cell
    }

    /// Page `page`'s thumbnail, rendered from the document as edited, under its revision.
    private func request(_ page: Int) {
        let size = session.sizes[page]
        let fit = min(Self.width / size.width, Self.width * 1.414 / size.height)
        let s = fit * (view.window?.screen.scale ?? 3)
        let rect = CGRect(x: 0, y: 0, width: (size.width * s).rounded(.up), height: (size.height * s).rounded(.up))
        let doc = session.pagesDocument
        store.request(Tiles.previewKey(page, rev: session.revision(of: page)), priority: Double(abs(page - current))) { doc.render(page: page, scale: s, rect: rect, cancel: $0) }
    }

    override func collectionView(_ cv: UICollectionView, didSelectItemAt ip: IndexPath) {
        if cv.isEditing {
            session.selectedPages.insert(ip.item)
            return
        }
        cv.deselectItem(at: ip, animated: false)
        pick(ip.item)
    }

    override func collectionView(_ cv: UICollectionView, didDeselectItemAt ip: IndexPath) {
        session.selectedPages.remove(ip.item)
    }

    // The pointer's Shift- and Command-click and a two-finger drag pick several pages, Select on.
    override func collectionView(_ cv: UICollectionView, shouldBeginMultipleSelectionInteractionAt ip: IndexPath) -> Bool { true }

    override func collectionView(_ cv: UICollectionView, didBeginMultipleSelectionInteractionAt ip: IndexPath) {
        session.selectingPages = true
        setSelecting(true)
    }

    // Selecting, a long press lifts a thumbnail to drag it to its new place.
    override func collectionView(_ cv: UICollectionView, canMoveItemAt ip: IndexPath) -> Bool { cv.isEditing }

    override func collectionView(_ cv: UICollectionView, moveItemAt from: IndexPath, to: IndexPath) {
        session.movePage(from: from.item, to: to.item)
    }

}

private final class ThumbnailCell: UICollectionViewCell {
    private let paper = UIView()
    private let image = CALayer()
    private let number = UILabel()
    /// Selecting, a picked page's mark (the selection's blue).
    private let check = UIImageView(image: UIImage(systemName: "checkmark.circle.fill"))
    private var page = -1
    private var selecting = false
    private var current = false

    override var isSelected: Bool {
        didSet { if isSelected != oldValue { mark() } }
    }

    override init(frame: CGRect) {
        super.init(frame: frame)
        paper.backgroundColor = Palette.paper
        paper.layer.shadowColor = UIColor.black.cgColor
        paper.layer.shadowOpacity = 0.12
        paper.layer.shadowRadius = 2
        paper.layer.shadowOffset = CGSize(width: 0, height: 1)
        image.isOpaque = true
        paper.layer.addSublayer(image)
        // The reader's text size, up to what the strip under the page holds (the cell says its page).
        number.font = UIFontMetrics(forTextStyle: .caption1).scaledFont(for: .monospacedDigitSystemFont(ofSize: 12, weight: .regular))
        number.adjustsFontForContentSizeCategory = true
        number.maximumContentSizeCategory = .extraExtraLarge
        number.textColor = .secondaryLabel
        number.textAlignment = .center
        contentView.addSubview(paper)
        contentView.addSubview(number)
        check.tintColor = Palette.accent
        check.backgroundColor = .white
        check.layer.cornerRadius = 11
        check.isHidden = true
        contentView.addSubview(check)
        isAccessibilityElement = true
        accessibilityTraits = .button
    }

    required init?(coder: NSCoder) { fatalError() }

    func show(page: Int, size: CGSize, current: Bool, keepImage: Bool = false) {
        let kept = keepImage && paper.bounds.size == size
        self.page = page
        let w = contentView.bounds.width
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        paper.frame = CGRect(x: (w - size.width) / 2, y: contentView.bounds.height - 24 - size.height, width: size.width, height: size.height)
        paper.layer.shadowPath = UIBezierPath(rect: paper.bounds).cgPath
        image.frame = paper.bounds
        if !kept {
            image.contents = nil
            image.backgroundColor = nil
        }
        check.frame = CGRect(x: paper.frame.maxX - 26, y: paper.frame.maxY - 26, width: 22, height: 22)
        CATransaction.commit()
        setCurrent(current)
        number.frame = CGRect(x: 0, y: contentView.bounds.height - 20, width: w, height: 20)
        number.text = "\(page + 1)"
        accessibilityLabel = Strings.page(page + 1)
    }

    func setCurrent(_ current: Bool) {
        self.current = current
        mark()
    }

    func setSelecting(_ on: Bool) {
        selecting = on
        mark()
    }

    /// The current page ringed; selecting, a picked page ringed in the selection's blue, with its mark.
    private func mark() {
        let picked = selecting && isSelected
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        paper.layer.borderColor = picked ? Palette.accent.cgColor : UIColor.tintColor.cgColor
        paper.layer.borderWidth = picked ? 3 : current ? 2 : 0
        check.isHidden = !picked
        CATransaction.commit()
        accessibilityTraits = picked || (!selecting && current) ? [.button, .selected] : .button
    }

    func set(_ r: RenderedImage, page: Int) {
        guard page == self.page else { return }
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        image.contents = r.image
        image.backgroundColor = r.solid
        CATransaction.commit()
    }
}