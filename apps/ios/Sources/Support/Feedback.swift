import AVFoundation
import OSLog
import UIKit

/// The app's one sound and its haptics (Settings ▸ Sounds and haptics). The sound is a quiet boop
/// when Auto-capture adds a page. It plays only with the app active, at most once a second, in the
/// ambient session, so the Ring/Silent switch mutes it and it mixes with whatever else is playing.
/// Haptics are the system's own feedback, so its System Haptics setting applies to them too.
/// Nothing loads until the scanner opens with sounds on.
@MainActor
enum Feedback {
    /// Settings' keys in `UserDefaults.standard` (the desktop and Android use the same keys). A key
    /// that isn't set is on.
    static let soundsKey = "sounds"
    static let pageAddedSoundKey = "sound-page-added"
    static let hapticsKey = "haptics"

    /// Any sound at all. Off, the camera's shutter click is silenced too, where iOS allows it.
    static var sounds: Bool { on(soundsKey) }
    private static var pageAddedSound: Bool { sounds && on(pageAddedSoundKey) }
    private static var haptics: Bool { on(hapticsKey) }

    private static let log = Logger(subsystem: Perf.subsystem, category: "feedback")
    private static var player: AVAudioPlayer?
    private static var last: CFTimeInterval = -.infinity

    private static func on(_ key: String) -> Bool {
        UserDefaults.standard.object(forKey: key) as? Bool ?? true
    }

    /// An impact haptic, unless Haptics is off.
    static func impact(_ style: UIImpactFeedbackGenerator.FeedbackStyle) {
        if haptics { UIImpactFeedbackGenerator(style: style).impactOccurred() }
    }

    /// A notification haptic (success, warning), unless Haptics is off.
    static func notify(_ type: UINotificationFeedbackGenerator.FeedbackType) {
        if haptics { UINotificationFeedbackGenerator().notificationOccurred(type) }
    }

    /// The scanner opened: the boop ready to play, if it may.
    static func prepare() {
        guard player == nil, pageAddedSound, let url = Bundle.main.url(forResource: "page-added", withExtension: "caf") else { return }
        // Ambient: muted by the Ring/Silent switch, and mixed with other audio rather than stopping it.
        try? AVAudioSession.sharedInstance().setCategory(.ambient)
        player = try? AVAudioPlayer(contentsOf: url)
        player?.prepareToPlay()
    }

    /// Auto-capture added a page: the success haptic, and the boop.
    static func pageAdded() {
        log.info("page added by Auto-capture")
        notify(.success)
        guard pageAddedSound, UIApplication.shared.applicationState == .active else { return }
        let now = CACurrentMediaTime()
        guard now - last >= 1 else { return }
        prepare()
        guard let player else { return }
        last = now
        player.currentTime = 0
        log.info("sound: page added (\(player.play() ? "played" : "didn't play"))")
    }
}
