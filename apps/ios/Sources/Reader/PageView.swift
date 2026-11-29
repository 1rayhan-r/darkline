import UIKit

/// One page on the canvas: white paper with a shadow, its preview stretched over it, sharp tiles on
/// top, then search hits and the selection. Layers change without implicit animation: everything
/// appears complete on the next frame.
@MainActor
final class PageView: UIView {
    private(set) var page = -1
    let previewLayer = CALayer()
    /// Tiles shown, by key; those of an earlier zoom stay below until the new ones cover the view.
    var tiles: [TileStore.Key: CALayer] = [:]
    private let hitsLayer = CAShapeLayer()
    private let currentHitLayer = CAShapeLayer()
    private let selectionLayer = CAShapeLayer()
    /// Page points to this view's points.
    private(set) var scale: CGFloat = 1

    override init(frame: CGRect) {
        super.init(frame: frame)
        backgroundColor = Palette.paper
        layer.shadowColor = UIColor.black.cgColor
        layer.shadowOpacity = 0.12
        layer.shadowRadius = 3
        layer.shadowOffset = CGSize(width: 0, height: 1)
        previewLayer.contentsGravity = .resize
        previewLayer.zPosition = 0
        hitsLayer.fillColor = Palette.hit.cgColor
        currentHitLayer.fillColor = Palette.currentHit.cgColor
        selectionLayer.fillColor = Palette.selection.cgColor
        for (l, z) in [(hitsLayer, 10.0), (currentHitLayer, 11.0), (selectionLayer, 12.0)] as [(CALayer, CGFloat)] {
            l.zPosition = z
            l.actions = ["path": NSNull()]
        }
        for l in [previewLayer, hitsLayer, currentHitLayer, selectionLayer] { layer.addSublayer(l) }
        isAccessibilityElement = true
        accessibilityTraits = .image
    }

    required init?(coder: NSCoder) { fatalError() }

    func show(page: Int, frame: CGRect, scale: CGFloat, count: Int) {
        let changed = page != self.page
        self.page = page
        self.scale = scale
        without {
            self.frame = frame
            layer.shadowPath = UIBezierPath(rect: bounds).cgPath
            previewLayer.frame = bounds
            if changed {
                previewLayer.contents = nil
                for l in tiles.values { l.removeFromSuperlayer() }
                tiles = [:]
                hitsLayer.path = nil
                currentHitLayer.path = nil
                selectionLayer.path = nil
            }
        }
        accessibilityLabel = Strings.pageOfCount(page + 1, count)
        accessibilityIdentifier = "page-\(page)"
    }

    func setPreview(_ image: CGImage) {
        without { previewLayer.contents = image }
    }

    func addTile(_ key: TileStore.Key, image: CGImage, frame: CGRect, z: CGFloat) {
        guard tiles[key] == nil else { return }
        let l = CALayer()
        without {
            l.contents = image
            l.frame = frame
            l.zPosition = z
            l.contentsGravity = .resize
            l.magnificationFilter = .linear
            layer.addSublayer(l)
        }
        tiles[key] = l
    }

    func removeTiles(where drop: (TileStore.Key) -> Bool) {
        without {
            for (k, l) in tiles where drop(k) {
                l.removeFromSuperlayer()
                tiles[k] = nil
            }
        }
    }

    func setHits(_ hits: [[CGRect]], current: Int?) {
        let all = UIBezierPath(), cur = UIBezierPath()
        for (i, h) in hits.enumerated() {
            for r in h { (i == current ? cur : all).append(UIBezierPath(rect: r.applying(.init(scaleX: scale, y: scale)).insetBy(dx: -1, dy: -1))) }
        }
        without {
            hitsLayer.path = hits.isEmpty ? nil : all.cgPath
            currentHitLayer.path = current == nil ? nil : cur.cgPath
        }
    }

    func setSelection(_ rects: [CGRect]) {
        let p = UIBezierPath()
        for r in rects { p.append(UIBezierPath(rect: r.applying(.init(scaleX: scale, y: scale)))) }
        without { selectionLayer.path = rects.isEmpty ? nil : p.cgPath }
    }

    private func without(_ f: () -> Void) {
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        f()
        CATransaction.commit()
    }
}
