import Foundation

// MARK: Loops section (docs/design.md#loops-section)

enum LoopText {
    enum Spot: Equatable {
        case top
        case after(LaneKey)
    }

    static func spot(_ panel: Panel) -> Spot? {
        guard !panel.loops.isEmpty else { return nil }
        guard let key = panel.loopsAfter, panel.lanes.contains(where: { $0.key == key }) else { return .top }
        return .after(key)
    }

    static func pill(_ loops: [LoopRow]) -> PillColors {
        if loops.contains(where: { $0.kind == .asking }) { return PillColors(bg: .clayCount, fg: .clayText) }
        if loops.contains(where: { $0.kind == .running }) { return PillColors(bg: .blueCount, fg: .blueText) }
        return PillColors(bg: .countBg, fg: .metaText)
    }

    static func label(_ issue: LoopIssue) -> String {
        issue.number.map { "#\($0)" } ?? issue.item
    }

    static func stage(_ issue: LoopIssue) -> String {
        issue.attempt > 1 ? "\(issue.stage), \(Words.attempt) \(issue.attempt)" : issue.stage
    }

    static func parkHead(_ park: LoopPark) -> String {
        let head = park.item + " " + park.reason
        return park.waited.isEmpty ? head : "\(head), \(Words.waitingFor) \(park.waited)"
    }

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
