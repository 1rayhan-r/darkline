#if DEBUG
import UIKit

/// A three-page PDF made at launch for the smoke test (`-ReaderSample`): a heading and text on each
/// page, and a link on the first to the last.
enum Sample {
    static func make() -> URL {
        let url = URL.temporaryDirectory.appending(path: "Sample.pdf")
        let page = CGRect(x: 0, y: 0, width: 612, height: 792)
        let body = String(repeating: "The quick brown fox jumps over the lazy dog. ", count: 60)
        let data = UIGraphicsPDFRenderer(bounds: page).pdfData { ctx in
            for n in 1...3 {
                ctx.beginPage()
                // Destinations and link areas are in PDF space (y up): the renderer doesn't flip them.
                if n == 3 { ctx.addDestination(withName: "end", at: CGPoint(x: 72, y: page.height - 72)) }
                ("Sample page \(n)" as NSString).draw(at: CGPoint(x: 72, y: 72), withAttributes: [.font: UIFont.boldSystemFont(ofSize: 24)])
                (body as NSString).draw(in: CGRect(x: 72, y: 120, width: 468, height: 560), withAttributes: [.font: UIFont.systemFont(ofSize: 12)])
                if n == 1 {
                    let link = CGRect(x: 72, y: 700, width: 200, height: 20)
                    ("Go to the last page" as NSString).draw(in: link, withAttributes: [.font: UIFont.systemFont(ofSize: 12), .foregroundColor: UIColor.systemBlue])
                    ctx.setDestinationWithName("end", for: CGRect(x: link.minX, y: page.height - link.maxY, width: link.width, height: link.height))
                }
            }
        }
        try? data.write(to: url)
        return url
    }
}
#endif
