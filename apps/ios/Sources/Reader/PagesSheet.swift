import SwiftUI
import UIKit

/// Every page as a thumbnail, the current one ringed, as a sheet (compact width); a tap goes there.
/// With an outline, the outline is a tab beside them, as in the iPad's sidebar.
struct PagesSheet: View {
    let session: ReaderSession
    @Environment(\.dismiss) private var dismiss
    @SceneStorage("sheet-outline") private var outlineShown = false

    var body: some View {
        NavigationStack {
            VStack(spacing: 0) {
                if !session.outline.isEmpty {
                    Picker(selection: $outlineShown) {
                        Text(Strings.pages).tag(false)
                        Text(Strings.outline).tag(true)
                    } label: { EmptyView() }
                        .pickerStyle(.segmented)
                        .padding(.horizontal, 16)
                        .padding(.vertical, 8)
                }
                if outlineShown, !session.outline.isEmpty {
                    OutlineList(session: session) {
                        session.go(to: $0)
                        dismiss()
                    }
                } else {
                    ThumbnailGrid(session: session, current: session.currentPage) { page in
                        session.go(to: .page(page, nil))
                        dismiss()
                    }
                    .ignoresSafeArea(edges: .bottom)
                }
            }
            .navigationTitle(Strings.pages)
            .navigationBarTitleDisplayMode(.inline)
            .toolbar { ToolbarItem(placement: .confirmationAction) { Button(Strings.done) { dismiss() } } }
        }
        .presentationDetents([.medium, .large])
    }
}

/// The thumbnails; `current` (the page the reader is on) is ringed and kept in view.
struct ThumbnailGrid: UIViewControllerRepresentable {
    let session: ReaderSession
    let current: Int
    let pick: (Int) -> Void
    func makeUIViewController(context: Context) -> ThumbnailController { ThumbnailController(session: session, pick: pick) }
    func updateUIViewController(_ c: ThumbnailController, context: Context) { c.setCurrent(current) }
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
        for ip in collectionView.indexPathsForVisibleItems where pages.contains(ip.item) { request(ip.item) }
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
        cell.show(page: page, size: CGSize(width: size.width * fit, height: size.height * fit), current: page == current)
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

    override func collectionView(_ cv: UICollectionView, didSelectItemAt ip: IndexPath) { pick(ip.item) }
}

private final class ThumbnailCell: UICollectionViewCell {
    private let paper = UIView()
    private let image = CALayer()
    private let number = UILabel()
    private var page = -1

    override init(frame: CGRect) {
        super.init(frame: frame)
        paper.backgroundColor = Palette.paper
        paper.layer.shadowColor = UIColor.black.cgColor
        paper.layer.shadowOpacity = 0.12
        paper.layer.shadowRadius = 2
        paper.layer.shadowOffset = CGSize(width: 0, height: 1)
        image.isOpaque = true
        paper.layer.addSublayer(image)
        number.font = .monospacedDigitSystemFont(ofSize: UIFont.preferredFont(forTextStyle: .caption1).pointSize, weight: .regular)
        number.textColor = .secondaryLabel
        number.textAlignment = .center
        contentView.addSubview(paper)
        contentView.addSubview(number)
        isAccessibilityElement = true
        accessibilityTraits = .button
    }

    required init?(coder: NSCoder) { fatalError() }

    func show(page: Int, size: CGSize, current: Bool) {
        self.page = page
        let w = contentView.bounds.width
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        paper.frame = CGRect(x: (w - size.width) / 2, y: contentView.bounds.height - 24 - size.height, width: size.width, height: size.height)
        paper.layer.shadowPath = UIBezierPath(rect: paper.bounds).cgPath
        paper.layer.borderColor = UIColor.tintColor.cgColor
        image.frame = paper.bounds
        image.contents = nil
        image.backgroundColor = nil
        CATransaction.commit()
        setCurrent(current)
        number.frame = CGRect(x: 0, y: contentView.bounds.height - 20, width: w, height: 20)
        number.text = "\(page + 1)"
        accessibilityLabel = Strings.page(page + 1)
    }

    func setCurrent(_ current: Bool) {
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        paper.layer.borderWidth = current ? 2 : 0
        CATransaction.commit()
        accessibilityTraits = current ? [.button, .selected] : .button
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
