// PDFKit (the engine behind Preview) timings for the comparison in docs/benchmarks.md. One JSON
// line on stdout.
//   pdfkit search FILE QUERY [FROM]   open, first hit, first hit from page FROM, whole document
//   pdfkit open FILE                  open, page count, first page drawn at 2x (CoreGraphics)
import Foundation
import PDFKit

func ms(_ t: Date) -> Double { Date().timeIntervalSince(t) * 1000 }
func footprint() -> (Double, Double) {
    var info = rusage_info_v4()
    let ok = withUnsafeMutablePointer(to: &info) { p in
        p.withMemoryRebound(to: rusage_info_t?.self, capacity: 1) { proc_pid_rusage(getpid(), RUSAGE_INFO_V4, $0) }
    }
    return ok == 0 ? (Double(info.ri_phys_footprint) / 1048576, Double(info.ri_lifetime_max_phys_footprint) / 1048576) : (0, 0)
}
func out(_ d: [String: Any]) {
    let data = try! JSONSerialization.data(withJSONObject: d, options: [.sortedKeys])
    print(String(decoding: data, as: UTF8.self))
}

let a = CommandLine.arguments
let t0 = Date()
guard let doc = PDFDocument(url: URL(fileURLWithPath: a[2])) else { out(["error": "open failed"]); exit(1) }
let openMs = ms(t0)
switch a[1] {
case "search":
    let q = a[3]
    let from = a.count > 4 ? max(0, (Int(a[4]) ?? 1) - 1) : 0
    var t = Date()
    let first = doc.findString(q, fromSelection: nil, withOptions: [.caseInsensitive])
    let firstMs = first == nil ? nil : ms(t) as Double?
    var fromMs: Double? = nil
    if from < doc.pageCount, let page = doc.page(at: from) {
        t = Date()
        let start = page.selection(for: NSRange(location: 0, length: 0))
        if doc.findString(q, fromSelection: start, withOptions: [.caseInsensitive]) != nil { fromMs = ms(t) }
    }
    t = Date()
    let all = doc.findString(q, withOptions: [.caseInsensitive])
    let wholeMs = ms(t)
    t = Date()
    _ = doc.findString(q, withOptions: [.caseInsensitive])
    let warmMs = ms(t)
    let f = footprint()
    out(["engine": "pdfkit", "open_ms": openMs, "pages": doc.pageCount, "first_hit_ms": firstMs as Any, "first_hit_from_ms": fromMs as Any,
         "ms": wholeMs, "warm_ms": warmMs, "hits": all.count, "footprint_mb": f.0, "footprint_peak_mb": f.1])
case "open":
    let n = doc.pageCount
    var t = Date()
    guard let page = doc.page(at: 0) else { out(["error": "no page"]); exit(1) }
    let box = page.bounds(for: .mediaBox)
    let w = Int(box.width * 2), h = Int(box.height * 2)
    let ctx = CGContext(data: nil, width: w, height: h, bitsPerComponent: 8, bytesPerRow: 0, space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
    ctx.setFillColor(CGColor(red: 1, green: 1, blue: 1, alpha: 1)); ctx.fill(CGRect(x: 0, y: 0, width: w, height: h))
    ctx.scaleBy(x: 2, y: 2)
    page.draw(with: .mediaBox, to: ctx)
    let drawMs = ms(t)
    t = Date()
    for i in 0..<n { _ = doc.page(at: i)?.bounds(for: .mediaBox) }
    let sizesMs = ms(t)
    let f = footprint()
    out(["engine": "pdfkit", "open_ms": openMs, "pages": n, "first_page_2x_ms": drawMs, "all_page_sizes_ms": sizesMs, "footprint_mb": f.0, "footprint_peak_mb": f.1])
default:
    out(["error": "unknown mode"])
}
