// Quit one process as the Dock's Quit does: a quit Apple Event to that app
// (NSRunningApplication.terminate), so it goes through the app's own quit path. Needs no
// accessibility permission and touches no other app. Used by scripts/exit-check.sh.
import AppKit

guard CommandLine.arguments.count > 1, let pid = Int32(CommandLine.arguments[1]) else {
  FileHandle.standardError.write("usage: mac-quit PID\n".data(using: .utf8)!)
  exit(2)
}
guard let app = NSRunningApplication(processIdentifier: pid) else {
  FileHandle.standardError.write("mac-quit: no app with pid \(pid)\n".data(using: .utf8)!)
  exit(1)
}
exit(app.terminate() ? 0 : 1)
