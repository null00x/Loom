import Foundation

package struct LoomCubeTurnTrack: Equatable {
    package static let samples = 60
    package static let duration = 0.25

    package let progress: [CGFloat]
    package let keyTimes: [Double]

    package init(from: CGFloat, to: CGFloat) {
        let samples = Self.samples
        progress = (0..<samples).map { step in
            let time = (Double(step) + 0.5) / Double(samples)
            return from + (to - from) * CGFloat(LoomResidualCurve.bezier(time, 0.42, 0, 0.58, 1))
        }
        keyTimes = (0...samples).map { Double($0) / Double(samples) }
    }
}
