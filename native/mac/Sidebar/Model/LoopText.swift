import Foundation

/// Where the All view draws the Loops section, and the words and colours
/// its views add to the core's (docs/design.md#loops-section).
enum LoopText {
    /// Where the section goes among the lanes.
    enum Spot: Equatable {
        case top
        case after(LaneKey)
    }

    /// Nil with no loop. Else after the lane the core names, or at the
    /// top when it names none or a lane the panel does not draw, so the
    /// section is never lost.
    static func spot(_ panel: Panel) -> Spot? {
        guard !panel.loops.isEmpty else { return nil }
        guard let key = panel.loopsAfter, panel.lanes.contains(where: { $0.key == key }) else { return .top }
        return .after(key)
    }

    /// The heading's count pill, by the core's count tint rule: clay while
    /// a loop asks, blue while one runs, else grey.
    static func pill(_ loops: [LoopRow]) -> PillColors {
        if loops.contains(where: { $0.kind == .asking }) { return PillColors(bg: .clayCount, fg: .clayText) }
        if loops.contains(where: { $0.kind == .running }) { return PillColors(bg: .blueCount, fg: .blueText) }
        return PillColors(bg: .countBg, fg: .metaText)
    }

    /// An issue row's label: "#41", or the whole key when it has no number.
    static func label(_ issue: LoopIssue) -> String {
        issue.number.map { "#\($0)" } ?? issue.item
    }

    /// An issue row's stage, with its attempt after the first:
    /// "Built, attempt 2".
    static func stage(_ issue: LoopIssue) -> String {
        issue.attempt > 1 ? "\(issue.stage), \(Words.attempt) \(issue.attempt)" : issue.stage
    }

    /// A park's head line: "app-two#39 needs a decision, waiting 13m".
    static func parkHead(_ park: LoopPark) -> String {
        let head = park.item + " " + park.reason
        return park.waited.isEmpty ? head : "\(head), \(Words.waitingFor) \(park.waited)"
    }

    /// The words a loop's card draws, top to bottom, for the views check.
    static func words(_ row: LoopRow) -> [String] {
        var out = [row.project]
        if !row.elapsed.isEmpty { out.append(row.elapsed) }
        out.append(row.status)
        out += row.issues.flatMap { [label($0), stage($0)] }
        out += [row.time, row.spend].compactMap { $0 }.flatMap { [$0.label, $0.text] }
        for park in row.parks {
            out.append(parkHead(park))
            if park.unannounced { out.append(Words.ownerNotTold) }
            out.append(park.question)
            if let copy = park.copy { out += [copy, Words.copy] }
        }
        if !row.card.error.isEmpty { out.append(row.card.error) }
        return out
    }
}
