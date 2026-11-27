// Preview's print path for comparisons (scripts/print-compare-macos.sh): PDFKit's
// printOperation(for:scalingMode:autoRotate:), in a process of its own (Preview itself is left
// alone).
//   pdfkit-print sheet FILE              ms from asking to the print sheet attached to a window
//   pdfkit-print spool FILE QUEUE [A-B]  print to that queue, no panel; ms to the end
import AppKit
import PDFKit

let args = CommandLine.arguments
guard args.count >= 3, let doc = PDFDocument(url: URL(fileURLWithPath: args[2])) else {
  FileHandle.standardError.write("usage: pdfkit-print sheet|spool FILE [QUEUE [A-B]]\n".data(using: .utf8)!)
  exit(2)
}
let app = NSApplication.shared
app.setActivationPolicy(.accessory)
let info = NSPrintInfo.shared.copy() as! NSPrintInfo
let t0 = Date()
func ms() -> String { String(format: "%.1f", Date().timeIntervalSince(t0) * 1000) }
if args[1] == "spool" {
  guard args.count >= 4, let printer = NSPrinter(name: args[3]) else { print("no printer"); exit(1) }
  info.printer = printer
  if args.count >= 5 {
    let r = args[4].split(separator: "-").compactMap { Int($0) }
    info.dictionary()[NSPrintInfo.AttributeKey.allPages] = false
    info.dictionary()[NSPrintInfo.AttributeKey.firstPage] = r[0]
    info.dictionary()[NSPrintInfo.AttributeKey.lastPage] = r[1]
  }
  guard let op = doc.printOperation(for: info, scalingMode: .pageScaleDownToFit, autoRotate: true) else { exit(1) }
  op.showsPrintPanel = false
  op.showsProgressPanel = false
  op.run()
  print(ms())
  exit(0)
}
let window = NSWindow(contentRect: NSRect(x: 200, y: 200, width: 900, height: 700), styleMask: [.titled], backing: .buffered, defer: false)
window.orderFrontRegardless()
guard let op = doc.printOperation(for: info, scalingMode: .pageScaleDownToFit, autoRotate: true) else { exit(1) }
op.runModal(for: window, delegate: nil, didRun: nil, contextInfo: nil)
Timer.scheduledTimer(withTimeInterval: 0.002, repeats: true) { _ in
  if window.attachedSheet != nil {
    print(ms())
    exit(0)
  }
}
app.run()
