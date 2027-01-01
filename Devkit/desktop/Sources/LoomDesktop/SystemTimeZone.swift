#if os(Linux) || os(Windows)
import CLoomHost
import Foundation
#if os(Windows)
import LoomRenderer
#if LOOM_PLATFORM_SERVICES
import PlatformServices
#endif
import ucrt
#endif

enum SystemTimeZone {
    #if os(Windows)
    static func use() {
        if let given = ProcessInfo.processInfo.environment["TZ"] { return take(given) }
        loom_time_zone { SystemTimeZone.take(String(cString: $0)) }
        _ = _putenv_s("TZ", "")
    }

    private static func take(_ name: String) {
        #if LOOM_PLATFORM_SERVICES
        let name = FoundationTimeZone.usableIdentifier(name)
        #endif
        guard _putenv_s("TZ", name) == 0 else { return }
        NSTimeZone.resetSystemTimeZone()
        NSTimeZone.default = .current
        _ = TimeZone.current
    }
    #endif

    static func follow() {
        loom_region_observe {
            DispatchQueue.main.async { SystemTimeZone.refresh() }
            loom_host_signal()
        }
    }

    static func refresh() {
        #if os(Windows)
        let previous = TimeZone.current.identifier
        use()
        if TimeZone.current.identifier != previous { NotificationCenter.default.post(name: .NSSystemTimeZoneDidChange, object: nil) }
        #if LOOM_PLATFORM_SERVICES
        SystemLanguage.refresh()
        #endif
        #else
        NSTimeZone.resetSystemTimeZone()
        tzset()
        NotificationCenter.default.post(name: .NSSystemTimeZoneDidChange, object: nil)
        #endif
    }
}
#endif
