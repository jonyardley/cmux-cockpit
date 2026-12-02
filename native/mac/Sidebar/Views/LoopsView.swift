import SwiftUI

// MARK: Loops section (docs/design.md#loops-section)

private enum LoopLook {
    static let column: CGFloat = 5
    static let pad: CGFloat = 10
    static let dot: CGFloat = 6
    static let rowGap: CGFloat = 3
    static let wellPadH: CGFloat = 7
    static let wellPadV: CGFloat = 5
}

struct LoopsSection: View {
    let loops: [LoopRow]
    var inLane = false

    var body: some View {
        VStack(alignment: .leading, spacing: Metrics.cardGap) {
            LoopsHeader(count: loops.count, colors: LoopText.pill(loops))
                .padding(.top, inLane ? -Metrics.cardGap : 0)
            ForEach(loops, id: \.key) { LoopCard(row: $0) }
        }
    }
}

private struct LoopsHeader: View {
    let count: Int
    let colors: PillColors

    var body: some View {
        HStack(spacing: Metrics.headerSpacing) {
            Color.clear.frame(width: Metrics.chevronWidth, height: Metrics.chevronHeight)
            Color.clear.frame(width: Metrics.laneMarker, height: Metrics.laneMarker)
            Text(Words.loops)
                .font(.system(size: Metrics.Font.section, weight: .semibold))
                .textCase(.uppercase)
                .tracking(Metrics.sectionTracking)
                .foregroundStyle(Color(Token.secondary))
                .lineLimit(1)
            CountPill(count: UInt64(count), colors: colors)
            Spacer(minLength: Metrics.minGap)
        }
        .font(.system(size: Metrics.Font.meta))
        .padding(.horizontal, Metrics.headerPadH)
        .padding(.vertical, Metrics.headerPadV)
        .padding(.top, Metrics.sectionGap - Metrics.headerPadV)
    }
}

private struct LoopCard: View {
    let row: LoopRow

    var body: some View {
        VStack(alignment: .leading, spacing: LoopLook.column) {
            HStack(spacing: Metrics.inlineGap) {
                Text(row.project)
                    .font(.system(size: Metrics.Font.control, weight: .semibold))
                    .foregroundStyle(Color(Token.text))
                    .lineLimit(1)
                Spacer(minLength: Metrics.minGap)
                Text(row.elapsed)
                    .font(.system(size: Metrics.Font.meta))
                    .monospacedDigit()
                    .foregroundStyle(Color(Token.metaText))
                    .lineLimit(1)
            }
            Text(row.status)
                .font(.system(size: Metrics.Font.meta, weight: .medium))
                .foregroundStyle(Color(row.statusInk))
                .lineLimit(2)
            if !row.issues.isEmpty {
                VStack(alignment: .leading, spacing: LoopLook.rowGap) {
                    ForEach(row.issues, id: \.item) { IssueRow(issue: $0) }
                }
            }
            GaugeGrid(gauges: [row.time, row.spend].compactMap { $0 })
            ForEach(row.parks, id: \.key) { park in
                ParkView(park: park, face: row.card.questionFace)
            }
            if !row.card.error.isEmpty {
                Text(row.card.error)
                    .font(.system(size: Metrics.Font.meta))
                    .foregroundStyle(Color(row.card.errorInk))
                    .lineLimit(2)
            }
        }
        .padding(LoopLook.pad)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(Color(Palette.Own.card), in: .rect(cornerRadius: Metrics.Radius.card))
        .overlay(Outline(selected: false))
    }
}

private struct IssueRow: View {
    let issue: LoopIssue
    @Environment(\.openURL) private var openURL

    var body: some View {
        let line = HStack(spacing: Metrics.inlineGap) {
            Circle().fill(Color(issue.ink)).frame(width: LoopLook.dot, height: LoopLook.dot)
            Text(LoopText.label(issue)).foregroundStyle(Color(Token.text)).lineLimit(1)
            Spacer(minLength: Metrics.inlineGap)
            Text(LoopText.stage(issue)).foregroundStyle(Color(issue.ink)).lineLimit(1).truncationMode(.middle)
        }
        .font(.system(size: Metrics.Font.meta))
        if let link = issue.url.flatMap(URL.init(string:)) {
            line.contentShape(.rect).onTapGesture { openURL(link) }.help(link.absoluteString)
        } else {
            line
        }
    }
}

// Copy goes straight to the pasteboard: the core has no event for a
// park's line (#453), and the line is the core's, never built here.
private struct ParkView: View {
    let park: LoopPark
    let face: Token
    @State private var copies = 0
    @State private var copied = false

    var body: some View {
        VStack(alignment: .leading, spacing: LoopLook.column) {
            Text(LoopText.parkHead(park))
                .font(.system(size: Metrics.Font.meta))
                .foregroundStyle(Color(Token.clayText))
                .lineLimit(2)
            if park.unannounced {
                Label(Words.ownerNotTold, systemImage: "exclamationmark.triangle.fill")
                    .font(.system(size: Metrics.Font.meta, weight: .semibold))
                    .foregroundStyle(Color(Token.clayText))
            }
            Text(park.question)
                .font(.system(size: Metrics.Font.meta))
                .foregroundStyle(Color(Token.secondary))
                .fixedSize(horizontal: false, vertical: true)
                .padding(.horizontal, LoopLook.wellPadH)
                .padding(.vertical, LoopLook.wellPadV)
                .frame(maxWidth: .infinity, alignment: .leading)
                .background(Color(face), in: .rect(cornerRadius: Metrics.Radius.chip))
            if let line = park.copy { copyLine(line) }
        }
    }

    private func copyLine(_ line: String) -> some View {
        HStack(spacing: Metrics.inlineGap) {
            Text(line)
                .font(.system(size: Metrics.Font.meta).monospaced())
                .foregroundStyle(Color(Token.text))
                .lineLimit(1)
                .truncationMode(.middle)
                .textSelection(.enabled)
            Spacer(minLength: Metrics.minGap)
            Button {
                copied = SidebarCore.copy(line)
                copies += 1
            } label: {
                Text(copied ? Words.copied : Words.copy)
                    .font(.system(size: Metrics.Font.meta, weight: .medium))
                    .foregroundStyle(Color(Token.secondary))
                    .fixedSize()
                    .chipFrame(Color(Palette.Own.card))
            }
            .buttonStyle(.plain)
            .help(line)
        }
        .padding(.horizontal, LoopLook.wellPadH)
        .padding(.vertical, LoopLook.wellPadV)
        .background(Color(Token.chipFace), in: .rect(cornerRadius: Metrics.Radius.chip))
        .task(id: copies) {
            guard copied else { return }
            try? await Task.sleep(for: .seconds(2))
            copied = false
        }
    }
}

extension LoopPark {
    fileprivate var key: String { item + "\n" + question }
}
