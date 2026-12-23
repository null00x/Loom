import Foundation
import LoomCoreAnimation
import XCTest

final class CubeTurnTrackTests: XCTestCase {
    func testEveryStepLastsEquallyLongAndTheTrackCoversTheWholeTurn() throws {
        let track = LoomCubeTurnTrack(from: 0, to: 1)
        XCTAssertEqual(track.progress.count, 60)
        XCTAssertEqual(track.keyTimes.count, 61)
        XCTAssertEqual(track.keyTimes.first, 0)
        XCTAssertEqual(track.keyTimes.last, 1)
        for (earlier, later) in zip(track.keyTimes, track.keyTimes.dropFirst()) {
            XCTAssertEqual(later - earlier, 1.0 / 60, accuracy: 1e-12)
        }
    }

    func testTheTurnEasesInAndOutBetweenItsEnds() {
        let track = LoomCubeTurnTrack(from: 0.3, to: 1)
        XCTAssertEqual(track.progress, track.progress.sorted())
        XCTAssertEqual(track.progress[0], 0.3, accuracy: 0.001)
        XCTAssertEqual(track.progress[59], 1, accuracy: 0.001)
        for step in 0..<30 {
            XCTAssertEqual(track.progress[step] + track.progress[59 - step], 1.3, accuracy: 1e-4)
        }
        XCTAssertLessThan(track.progress[1] - track.progress[0], (track.progress[30] - track.progress[29]) / 4)
    }

    func testATurnBackMirrorsTheTurnForward() {
        let forward = LoomCubeTurnTrack(from: 0, to: 1).progress, back = LoomCubeTurnTrack(from: 1, to: 0).progress
        for (ahead, behind) in zip(forward, back) { XCTAssertEqual(ahead + behind, 1, accuracy: 1e-12) }
    }
}
