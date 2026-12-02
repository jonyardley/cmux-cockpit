import AppKit
import Foundation

// Checks the sidebar's pure logic (Sidebar/Model/), compiled with the
// generated panel types by test.sh and run with the fixtures' folder and
// the pane's snapshots' folder as its arguments.
//
// The card words check: for each fixture, the words on each card are the
// words the terminal pane draws for that card in its 80 column snapshot of
// the same scene, card for card and in order.

var failures = 0

@MainActor
func check(_ ok: Bool, _ what: String) {
    if ok { print("ok: \(what)") } else { print("FAIL: \(what)"); failures += 1 }
}

let args = CommandLine.arguments
guard args.count == 3 else {
    print("usage: views-check <fixtures folder> <pane snapshots folder>")
    exit(2)
}
let fixtures = URL(fileURLWithPath: args[1], isDirectory: true)
let snapshots = URL(fileURLWithPath: args[2], isDirectory: true)

// MARK: Card words against the pane's snapshots

/// Which of the pane's snapshots draws each fixture's scene. card-menu is
/// the lanes scene with a menu open over it (its lanes, Needs you and Next
/// equal lanes.json's, checked below); editor and new-project are the
/// projects scene with the editor open (their card rows equal
/// projects.json's, checked below). A new fixture fails until it is named.
let sceneOf: [String: String] = [
    "lanes": "lanes",
    "card-menu": "lanes",
    "needs-and-next": "needs-and-next",
    "review-verdicts": "review-verdicts",
    "projects": "projects",
    "editor": "projects",
    "new-project": "projects",
    "ostinato": "ostinato",
]

/// Fixtures whose cards are some of another fixture's: filtered is the
/// lanes scene with All filtered to one project, which the pane never
/// draws (it shows every card), so its cards are checked against lanes.
let subsetOf: [String: String] = ["filtered": "lanes"]

/// The pane's bar down the lead of a card waiting on Jon (native/pane/
/// src/views/lanes.rs WAITING_BAR): a mark, read as the blank it stands in.
let waitingBar: Character = "▎"

/// The words of each card a snapshot draws, in order: a row that starts
/// at the card indent with a dot or hollow dot, then the rows indented
/// under it. The Needs you line and the tabs above the first lane or
/// project header are left out, as are headers. Each card's words are its
/// whitespace runs, its mark dropped.
func snapshotCards(_ text: String) -> [[String]] {
    let marks: Set<String> = ["●", "○"]
    var cards: [[String]] = []
    var inLanes = false
    var inLoops = false
    var current: [String]?
    for raw in text.split(separator: "\n", omittingEmptySubsequences: false) {
        let line = String(raw.map { $0 == waitingBar ? " " : $0 })
        let tokens = line.split(whereSeparator: \.isWhitespace).map(String.init)
        let isCard = line.hasPrefix("   ") && !line.hasPrefix("    ") && tokens.first.map(marks.contains) == true
        let isMore = line.hasPrefix("     ") && current != nil
        if let c = current, !isMore {
            cards.append(c)
            current = nil
        }
        if tokens.contains(Words.laneMark) && !isCard {
            inLoops = tokens.count == 3 && tokens[0] == Words.laneMark && tokens[1] == "LOOPS"
        }
        if !inLanes {
            inLanes = tokens.contains(Words.laneMark) && !isCard
            continue
        }
        if inLoops { continue }
        if isCard {
            current = Array(tokens.dropFirst())
        } else if isMore {
            current?.append(contentsOf: tokens)
        }
    }
    if let c = current { cards.append(c) }
    return cards
}

/// The words the sidebar draws on each card of a panel,
/// in order: the lanes in All, the card rows in Projects.
func panelCards(_ panel: Panel) -> [(title: String, words: [String])] {
    let split = { (runs: [String]) in runs.flatMap { $0.split(whereSeparator: \.isWhitespace).map(String.init) } }
    switch panel.view {
    case .all:
        return panel.lanes.flatMap(\.rows).map { row in
            let runs = CardText.runs(row)
            return (runs.first ?? "", split(runs))
        }
    case .projects:
        return panel.projects.compactMap(CardText.runs).map { ($0.first ?? "", split($0)) }
    }
}

func load(_ name: String) -> Panel? {
    guard let data = try? Data(contentsOf: fixtures.appendingPathComponent(name + ".json")) else { return nil }
    return try? JSONDecoder().decode(Panel.self, from: data)
}

let names = ((try? FileManager.default.contentsOfDirectory(atPath: fixtures.path)) ?? [])
    .filter { $0.hasSuffix(".json") }
    .map { String($0.dropLast(5)) }
    .sorted()
check(!names.isEmpty, "found the fixtures")
for name in names where subsetOf[name] == nil {
    guard let scene = sceneOf[name] else {
        check(false, "\(name): name the pane snapshot of its scene in sceneOf")
        continue
    }
    guard let panel = load(name) else {
        check(false, "\(name) decodes")
        continue
    }
    let path = snapshots.appendingPathComponent("\(scene)-80.txt")
    guard let text = try? String(contentsOf: path, encoding: .utf8) else {
        check(false, "\(name): read \(path.path)")
        continue
    }
    let drawn = snapshotCards(text)
    let ours = panelCards(panel)
    check(!ours.isEmpty, "\(name): has cards to compare")
    check(drawn.count == ours.count, "\(name): \(ours.count) cards, the pane draws \(drawn.count)")
    for (i, card) in ours.enumerated() where i < drawn.count {
        check(card.words == drawn[i], "\(name): card \"\(card.title)\" says \(card.words.joined(separator: " ")) | pane: \(drawn[i].joined(separator: " "))")
    }
}

// A filtered scene's cards are the whole scene's, word for word.
for (name, whole) in subsetOf {
    if let part = load(name), let all = load(whole) {
        let words = Dictionary(panelCards(all).map { ($0.title, $0.words) }, uniquingKeysWith: { a, _ in a })
        let cards = panelCards(part)
        check(!cards.isEmpty, "\(name): has cards to compare")
        for card in cards {
            check(words[card.title] == card.words, "\(name): \(card.title) reads as in \(whole)")
        }
    } else {
        check(false, "\(name) and \(whole) decode")
    }
}

// The scenes sceneOf shares really are the same cards.
if let lanes = load("lanes"), let menu = load("card-menu") {
    check(lanes.lanes == menu.lanes && lanes.needs == menu.needs && lanes.next == menu.next, "card-menu is lanes with a menu open")
}
if let projects = load("projects") {
    let cards = { (p: Panel) in p.projects.compactMap(CardText.runs) }
    for name in ["editor", "new-project"] {
        if let other = load(name) {
            check(cards(other) == cards(projects), "\(name) has the projects scene's cards")
        }
    }
}

// The fixed words the sidebar draws read as the pane draws them.
if let text = try? String(contentsOf: snapshots.appendingPathComponent("needs-and-next-80.txt"), encoding: .utf8),
    let panel = load("needs-and-next") {
    let lines = text.split(separator: "\n").map { $0.split(whereSeparator: \.isWhitespace).joined(separator: " ") }
    let next = NextText.target(panel.next)
    check(lines.contains("\(Words.next) \(next.title) \(next.place)"), "Next reads as the pane's")
    check(NextText.targetId(panel.next) == "n1", "a Next click outlines the card it goes to")
    check(lines.contains("\(panel.needs.label) \(panel.needs.wait)"), "Needs you reads as the pane's line")
    check(NeedsText.count(panel.needs) == "5", "the All tab counts 5")
    check(panel.needs.fill == .clay && panel.needs.ink == .clayText, "the count is clay while one waits late")
    check(Palette.rgba(Palette.Own.onFill, dark: false) == RGBA(0xFFFFFF), "the count's number is white on the core's fill")
    check(NeedsText.tap(panel.needs, from: .all) == [.reveal(id: "n1")], "a click on the count reveals the oldest waiting session")
    check(NeedsText.tap(panel.needs, from: .projects) == [.flipView, .reveal(id: "n1")],
          "from Projects, a click on the count goes back to All first")
    check(!TopText.showsNext(panel), "Next's line stays off while something waits: the All tab's count leads there")
    // A waiting row (Unsorted's one-line rows) keeps its age as its status
    // and says its reason on its detail line, in the waiting ink. The
    // scene's n1 ended on no label, so its row quotes the reply's last line
    // bare, with no "Your turn:", in grey.
    let rows = panel.lanes.flatMap(\.rows).map { r -> Card in
        switch r { case .card(let c): c }
    }
    let waitingRows = rows.filter { $0.density == .row && $0.waiting != nil }
    check(!waitingRows.isEmpty, "needs-and-next has waiting rows")
    for c in waitingRows {
        let quoted = c.wsId == "n1"
        check(c.status == c.age && c.detail.contains(": ") != quoted, "\(c.title): its age as status, its reason as detail")
        check(c.detailInk == (quoted ? .secondary : c.waiting?.ink), "\(c.title): the reason in the waiting ink, or grey quoted")
        check(lines.contains { $0.hasSuffix(c.detail) }, "\(c.title): the reason reads as the pane's line")
    }
    for c in rows where c.waiting == nil {
        check(c.detailInk == .secondary, "\(c.title): a detail not waiting is secondary")
    }
    // A waiting row's face is the wait's wash, with no edge or stripe; once
    // selected it takes the card's face and the outline.
    for c in waitingRows {
        check(CardText.wash(c, row: true) == c.waiting?.wash && CardText.restEdge(c, row: true) == .clear && CardText.stripe(c, row: true) == nil,
              "\(c.title): a waiting row is washed in its wait's colour")
        var picked = c
        picked.selected = true
        check(CardText.wash(picked, row: true) == nil, "\(c.title): selected, it takes the card's face")
    }
    // A wait of half an hour or more says so on a clay chip; a shorter one
    // keeps its plain age.
    let late = rows.filter { $0.late != nil }
    check(late.map(\.title) == ["Oldest question"], "needs-and-next: only the 30m wait is late")
    for c in late {
        check(c.late == LateWait(text: "waiting \(c.age)", ink: .clayText, face: .clayChipFace, edge: .clayChipEdge),
              "\(c.title): \"waiting \(c.age)\" on the clay chip")
    }
    var quiet = panel
    quiet.needs.count = 0
    quiet.needs.target = nil
    check(TopText.showsNext(quiet), "with nothing waiting, Next's line shows while it has somewhere to go")
    // On the only waiting session, the count still shows and taps to nothing.
    var alone = panel.needs
    alone.count = 1
    alone.target = nil
    check(NeedsText.shows(alone) && NeedsText.tap(alone, from: .all).isEmpty,
          "the count on the only waiting session shows and taps to nothing")
    check(NeedsText.tap(alone, from: .projects) == [.flipView],
          "from Projects, the count on the only waiting session still flips back to All")
}
if let text = try? String(contentsOf: snapshots.appendingPathComponent("review-verdicts-80.txt"), encoding: .utf8) {
    check(text.contains("\(Words.next)  \(Words.nextNothing)"), "Next with nowhere to go reads as the pane's")
}

if let panel = load("lanes") {
    let rows = panel.lanes.flatMap(\.rows)
    check(Set(rows.map(\.id)).count == rows.count, "each lane row has its own id")
    // A waiting card stays in its lane (issue #314): it draws the needs dot
    // on its badge in its waiting colour, its reason on its status line and
    // its age on the title row in the same ink, and shows its x.
    let cards = rows.map { r -> Card in
        switch r { case .card(let c): c }
    }
    let waiting = cards.filter { $0.waiting != nil }
    check(waiting.count == Int(panel.needs.count), "lanes: every waiting card is in its lane, \(waiting.count) of \(panel.needs.count)")
    if let chip = waiting.first(where: { $0.title == "Chip colours" }) {
        check(CardText.mark(chip) == .clay && chip.status.hasPrefix("Your turn: "), "Your turn draws a clay dot and its reason")
        check(CardText.dismissable(chip), "a waiting card shows its x under the pointer")
        check(CardText.ageInk(chip) == .clayText && CardText.titleAge(chip) == chip.age && !chip.age.isEmpty, "its age on the title row, in clay")
        check(chip.chips.allSatisfy { $0.kind != .size || ($0.face == .clayChipFace && $0.edge == .clayChipEdge && $0.pieces.allSatisfy { $0.ink == .clayText }) },
              "its size chip takes Your turn's clay")
        // It stands out as a whole (docs/design.md#waiting-card): the clay
        // edge and stripe, and no wash, which is a dense row's.
        check(CardText.restEdge(chip, row: false) == .clayCardEdge && CardText.stripe(chip, row: false) == .clay && CardText.wash(chip, row: false) == nil,
              "Your turn: a clay edge and stripe")
    } else {
        check(false, "lanes: Chip colours waits")
    }
    if let ask = waiting.first(where: { $0.title == "Release notes" }) {
        check(CardText.mark(ask) == .amber && ask.status == "Asking: allow git push?", "Asking draws an amber dot and its reason")
        check(CardText.restEdge(ask, row: false) == .amberCardEdge && CardText.stripe(ask, row: false) == .amber, "Asking: an amber edge and stripe")
        var picked = ask
        picked.selected = true
        check(CardText.stripe(picked, row: false) == .amber, "a selected waiting card keeps its stripe, inside the outline")
    } else {
        check(false, "lanes: Release notes asks")
    }
    for c in cards where c.waiting == nil {
        check(CardText.mark(c) == nil && CardText.ageInk(c) == .metaText && !CardText.dismissable(c),
              "\(c.title): no dot, no x and its age in the meta ink while it waits on nobody")
        let row = c.density == .row
        check(CardText.restEdge(c, row: row) == (row ? .clear : .cardEdge) && CardText.stripe(c, row: row) == nil
                  && CardText.wash(c, row: row) == nil && c.late == nil,
              "\(c.title): the plain edge, no stripe, no wash and no late chip while it waits on nobody")
    }
}

// The size chip leads a Projects card's chips and takes the wait's colour.
if let panel = load("projects") {
    let sized = panel.projects.compactMap { r -> Card? in
        if case .card(let c) = r, c.chips.contains(where: { $0.kind == .size }) { return c }
        return nil
    }
    check(!sized.isEmpty, "projects: a card with a size chip")
    for c in sized {
        let face: Token = c.waiting == nil ? .chipFace : (c.waiting?.mark == .amber ? .amberChipFace : .clayChipFace)
        check(c.chips.first?.kind == .size && c.chips.first?.face == face, "\(c.title): its size chip leads, in its wait's colour")
    }
}

// MARK: What the sidebar shows

let sample = load("lanes")
check(Showing.of(panel: nil, running: false) == .notRunning, "no panel, helper down: not running")
check(Showing.of(panel: nil, running: true) == .waiting, "no panel, helper up: waiting")
if let sample {
    check(Showing.of(panel: sample, running: true) == .panel(sample, stale: false), "a panel with the helper up is fresh")
    check(Showing.of(panel: sample, running: false) == .panel(sample, stale: true), "a panel with the helper down still shows, stale")
}

// MARK: Lane headers, Next and Needs you

if let panel = load("lanes") {
    for lane in panel.lanes {
        let mark = LaneText.chevron(lane)
        let want = lane.empty ? "" : (lane.collapsed ? Words.folded : Words.open)
        check(mark == want, "\(lane.name): fold mark")
        check(lane.collapsed ? lane.rows.isEmpty : true, "\(lane.name): a folded lane has no rows")
        check(lane.dropHint.text == "Drop here" && lane.dropHint.ink == .heading, "\(lane.name): Drop here in the heading ink, from the core")
        check(lane.mergeInk == (lane.faint ? .faint : .mergeText), "\(lane.name): its merge line in the merge green, or faint")
    }
    check(NeedsText.shows(panel.needs), "Needs you shows while something waits")
    // Every lane with a waiting card dots its heading, folded or open, in
    // clay while any of them is Your turn (issue #314).
    for lane in panel.lanes {
        let marks = lane.rows.compactMap { r -> Token? in
            switch r { case .card(let c): CardText.mark(c) }
        }
        if !marks.isEmpty {
            let want: Token = marks.contains(.clay) ? .clay : .amber
            check(lane.dot?.ink == want, "\(lane.name): its heading's dot is the needs dot")
        }
    }
}
if let panel = load("review-verdicts") {
    check(!NeedsText.shows(panel.needs), "Needs you hides with nothing waiting")
    check(!TopText.showsNext(panel), "Next's line hides with nowhere to go")
    check(NextText.isNothing(panel.next), "Next has nowhere to go")
    check(NextText.targetId(panel.next) == nil, "a Next click with nowhere to go outlines nothing")
    for lane in panel.lanes where !lane.mergeReady.isEmpty {
        check(lane.mergeInk == .mergeText || lane.faint, "\(lane.name): ready to merge in the merge green")
    }
    let empty = panel.lanes.filter(\.empty)
    check(!empty.isEmpty, "review-verdicts has an empty lane")
    for lane in empty {
        check(lane.pill.fg != .faint, "\(lane.name): an empty lane's pill takes the core's tint, faded but never faint")
        check(lane.mergeInk == (lane.faint ? .faint : .mergeText), "\(lane.name): its merge ink follows its faint heading")
    }
}
if let panel = load("needs-and-next") {
    check(NextText.ink(panel.next) == .greenText, "Next is in Ready's green, as the core picks it")
    let cards = panel.lanes.flatMap(\.rows).compactMap { r -> Card? in
        if case .card(let c) = r { return c }
        return nil
    }
    check(!cards.isEmpty && cards.allSatisfy { $0.readyInk == .greenText }, "the Ready pill's ink is the core's finished green")
}
check(NextText.ink(.nothing) == .metaText, "Next with nowhere to go is in the meta ink")

// MARK: Colours

/// Relative luminance, as WCAG defines it, of a colour over `ground`.
func luminance(_ c: RGBA, over ground: RGBA) -> Double {
    let a = c.opacity
    let channel = { (top: Double, bottom: Double) -> Double in
        let v = top * a + bottom * (1 - a)
        return v <= 0.03928 ? v / 12.92 : pow((v + 0.055) / 1.055, 2.4)
    }
    return 0.2126 * channel(c.red, ground.red) + 0.7152 * channel(c.green, ground.green)
        + 0.0722 * channel(c.blue, ground.blue)
}

func contrast(_ a: RGBA, _ b: RGBA) -> Double {
    let la = luminance(a, over: b)
    let lb = luminance(b, over: b)
    return (max(la, lb) + 0.05) / (min(la, lb) + 0.05)
}

for dark in [false, true] {
    let scheme = dark ? "dark" : "light"
    // The two grounds words sit on: the panel's off-white and a card's
    // solid face.
    let grounds = [("panel ground", Palette.rgba(.panelGround, dark: dark)), ("card face", Palette.rgba(.card, dark: dark))]
    for (where_, ground) in grounds {
        // Body ink at WCAG's 4.5; the state inks at 3, the finished green
        // the lowest.
        for (token, name) in [(Token.text, "text"), (.secondary, "secondary"), (.heading, "heading")] {
            check(contrast(Palette.rgba(token, dark: dark), ground) >= 4.5, "\(scheme): \(name) reads on the \(where_)")
        }
        for (token, name) in [(Token.blueText, "blueText"), (.clayText, "clayText"), (.greenText, "greenText"), (.amberText, "amberText"), (.redText, "redText"), (.metaText, "metaText"), (.openText, "openText"), (.mergedText, "mergedText")] {
            check(contrast(Palette.rgba(token, dark: dark), ground) >= 3, "\(scheme): \(name) reads on the \(where_)")
        }
    }
    // An open or merged PR's words sit on a card: body strength, as
    // docs/design.md claims for both sides.
    for (token, name) in [(Token.openText, "openText"), (.mergedText, "mergedText")] {
        check(contrast(Palette.rgba(token, dark: dark), Palette.rgba(.card, dark: dark)) >= 4.5, "\(scheme): \(name) reads at 4.5 on the card face")
    }
    // The helper-down notice sits on a countBg band: its title in text and
    // its why in secondary.
    for (token, name) in [(Token.text, "text"), (.secondary, "secondary")] {
        check(contrast(Palette.rgba(token, dark: dark), Palette.rgba(.countBg, dark: dark)) >= 4.5, "\(scheme): \(name) reads on the notice's countBg band")
    }
    // The third ink sits on the panel and on cards.
    for (where_, ground) in grounds {
        check(contrast(Palette.rgba(.tertiary, dark: dark), ground) >= 4.5, "\(scheme): tertiary reads on the \(where_)")
    }
    // A card's face differs from the panel; the card's hairline edge does
    // the rest of the work of reading as a tile.
    check(Palette.rgba(.card, dark: dark) != Palette.rgba(.panelGround, dark: dark), "\(scheme): a card's face is not the panel ground")
    let hues = [Token.blue, .clay, .green, .amber].map { Palette.rgba($0, dark: dark) }
    check(Set(hues.map(\.hex)).count == hues.count, "\(scheme): each state hue is its own")
    check(Palette.rgba(.clear, dark: dark).alpha == 0, "\(scheme): clear is no colour")
}
check(Palette.rgba(.panelGround, dark: false) != Palette.rgba(.panelGround, dark: true), "light and dark panel grounds differ")

// The light side of the extension's own colours, pinned here; see
// docs/design.md "Colour".
for (own, hex) in [(Palette.Own.tertiary, 0x73726C), (.grey, 0xA09E95)] as [(Palette.Own, UInt32)] {
    check(Palette.rgba(own, dark: false) == RGBA(hex), "light \(own) is \(String(format: "%06X", hex))")
}
check(Palette.rgba(Token.clayHalo, dark: false).hex == Palette.rgba(Token.clay, dark: false).hex, "a halo is its hue at an alpha")

// A waiting card's colours (docs/design.md#waiting-card), light side
// pinned here: its edge at 0x73, a row's wash at 0x29, and the chips in
// the wait's colour solid, the hue at 0x1A over the card.
let waitLight: [(Token, RGBA)] = [
    (.clayCardEdge, RGBA(0xD97757, 0x73)), (.amberCardEdge, RGBA(0xD9A03F, 0x73)),
    (.clayWash, RGBA(0xD97757, 0x29)), (.amberWash, RGBA(0xD9A03F, 0x29)),
    (.clayChipFace, RGBA(0xFBF1EE)), (.amberChipFace, RGBA(0xFBF5EB)),
    (.clayChipEdge, RGBA(0xD97757, 0x38)), (.amberChipEdge, RGBA(0xD9A03F, 0x38)),
]
for (token, pinned) in waitLight {
    check(Palette.rgba(token, dark: false) == pinned, "light \(token) is pinned")
}
check(Palette.rgba(.clayChipFace, dark: true) == RGBA(0x423934) && Palette.rgba(.amberChipFace, dark: true) == RGBA(0x423D32),
      "dark chip faces are the hue at 0x1A over the dark card")
for dark in [false, true] {
    let scheme = dark ? "dark" : "light"
    let ink = { (t: Token) in Palette.rgba(t, dark: dark) }
    // A chip in the wait's colour (the size chip, the late chip): its words
    // at body strength on its face, which is solid, so they read the same
    // on a card, under the pointer and on a waiting row's wash.
    for (words, face, name) in [(Token.clayText, Token.clayChipFace, "clay"), (.amberText, .amberChipFace, "amber")] {
        check(ink(face).alpha == 0xFF, "\(scheme): the \(name) chip face is solid")
        check(contrast(ink(words), ink(face)) >= 4.5, "\(scheme): \(name) words read at 4.5 on the \(name) chip (\(String(format: "%.2f", contrast(ink(words), ink(face)))))")
    }
    // A waiting dense row's words on its wash over the panel ground: the
    // title and its reason at body strength, its age and PR at the state
    // inks' 3.
    for (wash, words, name) in [(Token.clayWash, Token.clayText, "clay"), (.amberWash, .amberText, "amber")] {
        let ground = Palette.blend(ink(wash), over: Palette.rgba(.panelGround, dark: dark))
        for (t, n) in [(words, "its reason"), (.text, "text"), (.secondary, "secondary")] {
            check(contrast(ink(t), ground) >= 4.5, "\(scheme): \(n) reads at 4.5 on the \(name) wash")
        }
        check(contrast(ink(.metaText), ground) >= 3, "\(scheme): metaText reads on the \(name) wash")
        // A badge's needs dot is ringed in what the row shows: the wash at
        // rest, and the hover wash over the wash under the pointer, not
        // the hover wash over the bare ground.
        check(Palette.rowGround(wash: wash, hovering: false, dark: dark) == ground, "\(scheme): the ring on a row washed \(name) is its wash at rest")
        let lit = Palette.rowGround(wash: wash, hovering: true, dark: dark)
        check(lit == Palette.blend(Palette.rgba(Palette.Own.hover, dark: dark), over: ground)
                  && lit != Palette.rowGround(wash: nil, hovering: true, dark: dark),
              "\(scheme): under the pointer the ring on a row washed \(name) keeps its wash")
    }
    let bare = Palette.rgba(.panelGround, dark: dark)
    check(Palette.rowGround(wash: nil, hovering: false, dark: dark) == bare
              && Palette.rowGround(wash: nil, hovering: true, dark: dark) == Palette.blend(Palette.rgba(Palette.Own.hover, dark: dark), over: bare),
          "\(scheme): a row waiting on nobody rings in the ground, or the hover over it")
    // A waiting card's edge shows on its face at least as plainly as the
    // hairline it replaces.
    for edge in [Token.clayCardEdge, .amberCardEdge] {
        let card = Palette.rgba(.card, dark: dark)
        check(contrast(ink(edge), card) > contrast(ink(.cardEdge), card), "\(scheme): \(edge) shows more than the hairline")
    }
}

// MARK: Projects

/// A line's words, one space apart.
func squeezed(_ line: Substring) -> String {
    line.split(whereSeparator: \.isWhitespace).joined(separator: " ")
}

// Each Projects row that is not a card reads as the pane draws it, in the
// pane's order: the headers, "+ New project", Quiet and the quiet rows.
if let panel = load("projects"),
    let text = try? String(contentsOf: snapshots.appendingPathComponent("projects-80.txt"), encoding: .utf8) {
    let lines = text.split(separator: "\n").map(squeezed)
    let rows = panel.projects.compactMap(ProjectText.words).map { $0.joined(separator: " ") }
    check(rows.count >= 4, "projects: has headers, + New project, Quiet and a quiet row")
    var at = 0
    for row in rows {
        let found = lines[at...].firstIndex(of: row)
        check(found != nil, "projects: \"\(row)\" reads as the pane's, in its order")
        if let found { at = found + 1 }
    }
    let heads = panel.projects.compactMap { r -> ProjectHead? in
        if case .header(let h) = r { return h }
        return nil
    }
    check(heads.allSatisfy { !$0.menu.isEmpty }, "projects: every header has its menu")
    check(Set(panel.projects.map(\.id)).count == panel.projects.count, "projects: each row has its own id")
    check(ProjectText.editor(panel) == nil, "projects: no editor open")
}
if let projects = load("projects") {
    let words = { (p: Panel) in p.projects.compactMap(ProjectText.words) }
    for name in ["editor", "new-project"] {
        if let other = load(name) {
            check(words(other) == words(projects), "\(name) lists the projects scene's rows")
            check(ProjectText.listed(other).count == other.projects.count - 1, "\(name): the editor is the sheet, not a row")
            let e = ProjectText.editor(other)
            check(e != nil, "\(name): the editor is open")
            check(e.map { $0.colors.count == 16 && $0.colors.allSatisfy { ProjectText.hex($0) != nil } } == true, "\(name): sixteen colours, each a hex")
        }
    }
    check(load("new-project").flatMap(ProjectText.editor)?.isNew == true, "new-project's editor is new")
}

// The words the sidebar keeps for itself are the core's. The core is found
// from this file, not from the snapshots folder, so it needs no pane.
let native = URL(fileURLWithPath: #filePath).appendingPathComponent("../../../..").standardizedFileURL
func source(_ path: String) -> String {
    (try? String(contentsOf: native.appendingPathComponent(path), encoding: .utf8)) ?? ""
}
let panelRs = source("core/src/panel/mod.rs")
for (name, word) in [("NEW_PROJECT_LABEL", Words.newProject), ("QUIET_LABEL", Words.quiet), ("PLUS_MARK", Words.plus),
                     ("NEW_SESSION_IN", Words.newSessionIn)] {
    check(panelRs.contains("pub const \(name): &str = \"\(word)\";"), "\(name) is \"\(word)\"")
}
// The editor's words, pinned here.
let editorWords = [
    (Words.folder, "Folder"), (Words.name, "Name"), (Words.colour, "Colour"), (Words.icon, "Icon"),
    (Words.newProjectTitle, "New project"), (Words.editProjectTitle, "Edit project"), (Words.add, "Add"), (Words.done, "Done"), (Words.cancel, "Cancel"),
    (Words.projectName, "Project name"), (Words.searchIcons, "Search icons"), (Words.openFolders, "Or one you have open"),
]
for (word, pinned) in editorWords {
    check(word == pinned, "the editor's \"\(pinned)\"")
}
// The sidebar's own words outside the editor, pinned here. "Drop here"
// is the core's, carried on each lane.
let ownWords = [
    (Words.ready, "Ready"), (Words.messageAgent, "Message agent…"),
    (Words.messagePrompt, "Message for the agent in"), (Words.send, "Send"),
    (Words.notSent, "Not sent: the cockpit could not take it. Try again."),
    (Words.newSession, "New session"), (Words.newSessionIn, "New session in"),
    (Words.noFolder, "(no folder)"), (Words.noProject, "No project (home folder)"),
    (Words.filterByProject, "Filter by project"), (Words.everything, "Everything"),
    (Words.filterNoProject, "No project"), (Words.only, "only"),
    (Words.showEverything, "Show every project"), (Words.of, "of"),
]
for (word, pinned) in ownWords {
    check(word == pinned, "the sidebar's \"\(pinned)\"")
}
// A badge's corner is 0.3 of its side, rounded (docs/design.md#badge-tile).
for (side, corner) in [(26.0, 8.0), (22, 7), (18, 5), (16, 5), (14, 4), (9, 3)] {
    check(BadgeCorner.radius(side) == corner, "a \(Int(side)) badge's corner is \(Int(corner))")
}
// The light side of the panel's own colours, pinned here.
let ownLight: [(Palette.Own, RGBA)] = [
    (.card, RGBA(0xFFFFFF)), (.readyEdge, RGBA(0x788C5D, 0x47)), (.cardHover, RGBA(0xF7F6F2)),
    (.hover, RGBA(0x7F7F7F, 0x14)), (.dropTarget, RGBA(0x141413, 0x1F)), (.zoneLit, RGBA(0xE7E4D9)),
    (.filterEdge, RGBA(0x3B6FB6)),
]
for (own, pinned) in ownLight {
    check(Palette.rgba(own, dark: false) == pinned, "light \(own) is pinned")
}
// The lane hues' light side, pinned here.
for (token, hex) in [(Token.laneViolet, 0x7A5BA6), (.laneTeal, 0x2E8A86), (.laneRose, 0xB04A75)] as [(Token, UInt32)] {
    check(Palette.rgba(token, dark: false) == RGBA(hex), "light \(token) is \(String(format: "%06X", hex))")
}
check(Palette.rgba(.readyBg, dark: false) == RGBA(Palette.rgba(Token.green, dark: false).hex, 0x1F), "readyBg is the finished green, faint")
check(Palette.rgba(.readyEdge, dark: false).hex == Palette.rgba(Token.green, dark: false).hex, "Next's edge is the Ready pill's green")
if let panel = load("projects") {
    let pills = panel.projects.compactMap { r -> PillColors? in
        if case .quietHeader(_, _, let pill) = r { return pill }
        return nil
    }
    check(pills == [PillColors(bg: .countBg, fg: .metaText)], "the Quiet pill is the core's QUIET_PILL, carried on its row")
}

// "+ New project" draws its plus as an icon, so its label is the words
// alone; a quiet project with no folder fades, one with a folder does not.
check(ProjectText.newProjectLabel == "New project", "+ New project's label drops the plus it draws as an icon")
check(ProjectText.quietOpacity(canOpen: true) == 1, "a quiet project with a folder is whole")
check(ProjectText.quietOpacity(canOpen: false) == 0.55, "a quiet project with no folder fades to 0.55")
if let panel = load("projects") {
    let icons = panel.projects.compactMap { r -> String? in
        switch r {
        case .header(let h): h.icon
        case .quiet(_, _, _, _, let icon, _, _): icon
        default: nil
        }
    }
    check(!icons.isEmpty && icons.allSatisfy { !$0.isEmpty }, "projects: every header and quiet row has an icon for its badge")
}

// Copy PR link and Copy branch sit straight after Open PR, on a card that
// has a PR link or a branch, and on no other.
if let panel = load("lanes") {
    let menus = panel.lanes.flatMap(\.rows).compactMap { row -> [MenuItem]? in
        guard case .card(let card) = row else { return nil }
        return card.menu
    }
    let words = { (menu: [MenuItem]) in menu.map { if case .item(let label, _) = $0 { label } else { "" } } }
    check(menus.contains { words($0).contains("Copy PR link") && words($0).contains("Copy branch") }, "lanes: a card offers both copies")
    check(menus.contains { !words($0).contains("Copy PR link") }, "lanes: a card with no PR link offers no Copy PR link")
    for menu in menus {
        let copies = words(menu).filter { $0.hasPrefix("Copy ") }
        let at = menu.firstIndex { if case .item(_, .openPr) = $0 { true } else { false } }
        let after = at.map { Array(words(menu).dropFirst($0 + 1).prefix(copies.count)) }
        check(after == copies, "lanes: \(copies) follow Open PR")
    }
}
check(SidebarAction.pick(.copyBranch, on: "W1") == [.menu(.openCard(id: "W1")), .menu(.pick(.copyBranch))], "Copy branch opens its card's menu first")

// A pick opens the menu it was made from, then picks, in that order.
check(ProjectMenu.pick(.editProject, key: "k", quiet: true) == [.menu(.openProject(key: "k", quiet: true)), .menu(.pick(.editProject))], "a project menu pick opens its menu first")

// Typing in the sheet only ever edits: each change is one edit, and the
// sheet's source sends through nothing but its edit-only `send`.
if let e = load("editor").flatMap(ProjectText.editor) {
    let before = EditorDraft(e)
    var after = before
    after.name += "x"
    check(before.changes(to: after) == [.name(e.name + "x")], "typing a name sends the name")
    after = before
    after.folder = "/tmp/a"
    after.search = "star"
    check(before.changes(to: after) == [.folder("/tmp/a"), .search("star")], "the folder and the search send themselves")
    check(before.changes(to: before).isEmpty, "nothing typed sends nothing")
}
// A new project's Name follows the name the core gives it from the folder,
// once the core has the folder as typed and no name typed since is pending.
if let e = load("new-project").flatMap(ProjectText.editor) {
    var core = e
    core.root = "~/dev/app-one"
    core.name = "App One"
    var draft = EditorDraft(e)
    draft.folder = "~/dev/app-one"
    check(EditorDraft.derivedName(core, draft: draft, namedSinceFolder: false) == "App One", "the folder's name shows in Name")
    check(EditorDraft.derivedName(core, draft: draft, namedSinceFolder: true) == nil, "a name typed after the folder stays")
    draft.folder = "~/dev/app-one/x"
    check(EditorDraft.derivedName(core, draft: draft, namedSinceFolder: false) == nil, "a stale folder names nothing")
    core.isNew = false
    draft.folder = core.root
    check(EditorDraft.derivedName(core, draft: draft, namedSinceFolder: false) == nil, "an edited project keeps its typed name")
} else {
    check(false, "the new-project fixture has an editor")
}
let sheet = URL(fileURLWithPath: #filePath).appendingPathComponent("../../../Sidebar/Views/EditorSheet.swift").standardizedFileURL
if let code = try? String(contentsOf: sheet, encoding: .utf8) {
    let named = code.components(separatedBy: "SidebarAction.").dropFirst()
    check(!code.contains("Outbox") && named.allSatisfy { $0.hasPrefix("Edit") }, "the sheet sends nothing but edits")
    check(!code.contains("onKeyPress") && !code.contains(".menu(") && !code.contains("switchTo"), "the sheet has no card action")
} else {
    check(false, "read \(sheet.path)")
}

// MARK: Chips and the card's parts

func chipOf(_ kind: ChipKind, _ text: String, url: String? = nil, action: Bool = false) -> Chip {
    Chip(kind: kind, pieces: [Piece(text: text, ink: .secondary)], face: .chipFace, edge: .chipEdge, givesWay: kind == .branch, url: url, isAction: action)
}
let glued = ChipFit.glued([chipOf(.pr, "#3"), chipOf(.diff, "+1"), chipOf(.branch, "feat"), chipOf(.diff, "+2")])
check(glued.map(CardText.chip) == ["#3 +1", "feat", "+2"], "a diff size joins only the PR before it")
check(glued.first?.kind == .pr, "the PR keeps its kind")

// A narrow card falls back to the core's short status, its tail dropped
// whole; a status with no short form, such as a question, has one form.
if let panel = load("lanes") {
    let cards = panel.lanes.flatMap(\.rows).compactMap { r -> Card? in
        if case .card(let c) = r { return c }
        return nil
    }
    let running = cards.first { $0.status.hasPrefix("Running") }
    check(running.map(CardText.statusForms) == ["Running 5m · 1 shell, 1 agent", "Running 5m…"],
          "the work's counts give way whole, marked with an ellipsis")
    let asking = cards.first { $0.status.hasPrefix("Asking") || $0.status.hasPrefix("Your turn") }
    check(asking.map { CardText.statusForms($0).count } == 1, "a waiting card's question has one form")
}

// The chips row's two lines: the size, PR and diff; then the branch, ports
// and actions, each line in the core's order.
let row = [chipOf(.size, "Quick"), chipOf(.pr, "#3"), chipOf(.diff, "+1"), chipOf(.branch, "feat"),
           chipOf(.port, ":5173 ↗"), chipOf(.action, "Make a project", action: true)]
let split = ChipLines(row)
check(split.pr.map(CardText.chip) == ["Quick", "#3", "+1"], "the PR's line holds the size, the PR and its diff")
check(split.branch.map(CardText.chip) == ["feat", ":5173 ↗", "Make a project"], "the branch's line holds the branch, the ports and the actions")
check(ChipLines([]).isEmpty && !split.isEmpty, "no chips, no lines")

// A dirty branch's mark is drawn as a dot, not words.
let dirty = Chip(kind: .branch, pieces: [Piece(text: "feat", ink: .secondary), Piece(text: ChipFit.dirtyMark, ink: .secondary)],
                 face: .chipFace, edge: .chipEdge, givesWay: true, url: nil, isAction: false)
check(ChipFit.branch(dirty).dirty && ChipFit.branch(dirty).pieces.map(\.text) == ["feat"], "a dirty branch: its name, and a dot")
check(!ChipFit.branch(chipOf(.branch, "feat")).dirty, "a clean branch has no dot")

// What a tap on each chip does.
let pr = URL(string: "https://github.com/o/r/pull/3")
check(ChipTap.of(chipOf(.pr, "#3", url: pr?.absoluteString), id: "W1") == pr.map(ChipTap.open), "a PR opens its page")
check(ChipTap.of(chipOf(.port, ":5173", url: "http://localhost:5173"), id: "W1") == URL(string: "http://localhost:5173").map(ChipTap.open), "a port opens on localhost")
check(ChipTap.of(chipOf(.pr, "#3", url: pr?.absoluteString), id: "W1", prOpens: false) == .none,
      "a full card's PR leaves the tap to the card (issue #72)")
check(ChipTap.of(chipOf(.port, ":5173", url: "http://localhost:5173"), id: "W1", prOpens: false) != .none, "a full card's port still opens")
check(ChipTap.of(chipOf(.pr, "#3"), id: "W1") == .none, "a PR with no link leaves the tap to the card")
check(ChipTap.of(chipOf(.branch, "feat"), id: "W1") == .none, "the branch leaves the tap to the card")
check(ChipTap.of(chipOf(.action, "Make a project", action: true), id: "W1") == .send(SidebarAction.pick(.newProjectFromFolder, on: "W1")),
      "Make a project, with no name, picks it too")
for word in ["To review →", "Park", "Close", "Keep"] {
    check(ChipTap.of(chipOf(.action, word, action: true), id: "W1") == .none, "\(word), an action it does not know, does nothing")
}
check(ChipTap.of(chipOf(.action, "Make \"x\" a project", action: true), id: "W1") == .send(SidebarAction.pick(.newProjectFromFolder, on: "W1")),
      "Make project picks the card menu's own item")

// A badge's glyph reads on its face (issue #2).
check(BadgeInk.glyph(on: 0xB0AEA5) == BadgeInk.dark, "a light face (#B0AEA5) takes the dark glyph")
// Clay reads better in dark.
check(BadgeInk.glyph(on: 0xD97757) == BadgeInk.dark, "clay (#D97757) takes the dark glyph")
check(BadgeInk.glyph(on: 0x3B6FB6) == BadgeInk.light, "blue (#3B6FB6) takes the white glyph")
check(BadgeInk.glyph(on: 0x000000) == BadgeInk.light && BadgeInk.glyph(on: 0xFFFFFF) == BadgeInk.dark, "black takes white, white takes dark")
check(BadgeInk.fallback == Palette.rgba(Palette.Own.grey, dark: false).hex, "no colour is the extension's grey")

// The halo round a status dot comes from the core with its icon: over
// the lanes scene, a live filled dot has its own hue's halo, a hollow dot
// and finished green none.
if let panel = load("lanes") {
    let halos: [Token: Token] = [.blue: .blueHalo, .clay: .clayHalo, .amber: .amberHalo, .mergeGreen: .mergeHalo]
    for case .card(let c) in panel.lanes.flatMap(\.rows) {
        let want = c.icon.glyph == CardText.filledDot ? c.icon.ink.flatMap { halos[$0] } ?? .clear : .clear
        check(c.icon.halo == want, "\(c.title): its dot's halo is its hue's, as the core picks it")
    }
}
check(Palette.rgba(Token.mergeHalo, dark: false).hex == Palette.rgba(Token.mergeGreen, dark: false).hex, "ready to merge's halo is its green at an alpha")
check(Palette.rgba(Token.mergeGreen, dark: false) != Palette.rgba(Token.green, dark: false), "ready to merge is not the finished green")

// Over the fixtures: the age on the title row only while the status line
// has none, so no card reads two; the bar held to 0 to 1.
for name in ["lanes", "projects"] {
    guard let panel = load(name) else { continue }
    let cards = panel.lanes.flatMap(\.rows).compactMap { r -> Card? in
        if case .card(let c) = r { return c }
        return nil
    } + panel.projects.compactMap { r -> Card? in
        if case .card(let c) = r { return c }
        return nil
    }
    for card in cards {
        for chip in card.chips where chip.isAction {
            check(ChipTap.of(chip, id: card.wsId) != .none, "\(name): \(card.title)'s \(CardText.chip(chip)) acts")
        }
    }
    if name == "lanes" {
        check(cards.contains { !CardText.titleAge($0).isEmpty }, "lanes: an untimed status puts the age on the title row")
        check(Set(cards.map(\.density)) == [.full, .compact, .row], "lanes: has every density")
    }
}
var bar = Card(wsId: "W", icon: Icon(glyph: "○", ink: nil, halo: .clear), title: "t", density: .full, badge: Badge(icon: "terminal", color: nil),
               unread: "", ready: false, readyInk: .greenText, pinned: false, progress: 1.5, helpers: "", status: "", statusShort: "", statusInk: .faint, age: "",
               statusHasAge: false, leftOff: "", chips: [], rowPr: nil, detail: "", detailInk: .secondary, detailLines: 2, waiting: nil, late: nil, waitingTab: nil, rank: 0,
               movable: true, dimmed: false, selected: false, menu: [], run: nil)
check(CardText.progress(bar) == 1, "a bar past the end stops full")
bar.progress = -0.5
check(CardText.progress(bar) == 0, "a bar before the start stays empty")
bar.progress = .nan
check(CardText.progress(bar) == 0, "a bar with no number stays empty")
bar.age = "3m"
check(CardText.titleAge(bar) == "3m", "an untimed status puts the age on the title row")
bar.statusHasAge = true
check(CardText.titleAge(bar).isEmpty, "a timed status keeps the title row free of a second time")
bar.progress = nil
check(CardText.progress(bar) == nil, "no value, no bar")
check(CardText.rowPrTitle(bar) == nil, "a card with no PR says no PR title")
bar.rowPr = RowPr(tag: "#171", title: "", ink: .metaText)
check(CardText.rowPrTitle(bar) == nil, "a PR with no title adds none")
bar.rowPr = RowPr(tag: "#171", title: "Row cards show their PR", ink: .mergeText)
check(CardText.rowPrTitle(bar) == "· Row cards show their PR", "a row's PR title follows the session's after a dot")
check(CardText.waitingTab(bar) == nil && CardText.tabTarget(bar) == nil, "no waiting tab, no tab line and no tab to select")
bar.waitingTab = WaitingTab(title: "", surfaceId: "9A8CD62C-CD0B-4C88-8063-C0633918D83B")
check(CardText.waitingTab(bar) == nil, "a tab with no title draws no line")
check(CardText.tabTarget(bar) == "9A8CD62C-CD0B-4C88-8063-C0633918D83B", "but a click still selects that tab")
bar.waitingTab = WaitingTab(title: "Fix CI lint", surfaceId: "9A8CD62C-CD0B-4C88-8063-C0633918D83B")
check(CardText.waitingTab(bar) == "Fix CI lint", "a waiting tab names its title")
check(CardText.tabTarget(bar) == "9A8CD62C-CD0B-4C88-8063-C0633918D83B", "and a click selects that tab")

// The core's words the panel matches on.
let marks = source("core/src/panel/mod.rs")
for (name, word) in [("DIRTY_MARK", ChipFit.dirtyMark), ("DOT", CardText.filledDot)] {
    check(marks.contains("pub const \(name): &str = \"\(word)\";"), "\(name) is \"\(word)\"")
}

// MARK: The add button

// A project with a folder reads its name; one with none says why.
let withFolder = AddProject(key: "/dev/app", name: "App", color: 0xD97757, icon: "star.fill", canOpen: true, chosen: false)
let noFolder = AddProject(key: "/dev/notes", name: "Notes", color: nil, icon: "leaf.fill", canOpen: false, chosen: false)
check(AddText.label(withFolder) == "App", "a project with a folder reads its name")
check(AddText.label(noFolder) == "Notes (no folder)", "a project with no folder says why")
// Only All carries the menu, and every fixture in All has one.
for name in sceneOf.keys.sorted() {
    if let panel = load(name) {
        check((AddText.menu(panel) != nil) == (panel.view == .all), "\(name): the add button only in All")
    }
}
if var panel = load("lanes") {
    check(AddText.menu(panel)?.projects.isEmpty == false, "lanes: the add menu lists the projects")
    panel.view = .projects
    check(AddText.menu(panel) == nil, "no add button once Projects is on, whatever the panel carries")
}

// MARK: The filter

if let panel = load("filtered") {
    let menu = FilterText.menu(panel)
    check(menu.map(FilterText.isOn) == true, "filtered: the filter is on")
    check(menu.flatMap(FilterText.chip)?.label == "App One only", "filtered: the chip names the project")
    check(menu.flatMap(FilterText.chip)?.color == 0xD97757, "filtered: the chip carries its colour")
    let counts = panel.lanes.map(FilterText.count)
    check(counts == ["0 of 8", "0 of 2", "0 of 2", "0 of 1", "1 of 2"], "filtered: each header counts shown of held: \(counts)")
    check(panel.add?.projects.first?.chosen == true, "filtered: the add menu leads with the filtered project, ticked")
}
if var panel = load("lanes"), let menu = FilterText.menu(panel) {
    check(!FilterText.isOn(menu) && FilterText.chip(menu) == nil, "lanes: no filter, no chip")
    check(panel.lanes.map(FilterText.count) == panel.lanes.map { String($0.count) }, "lanes: unfiltered counts read as today")
    let none = FilterMenu(projects: menu.projects, noProject: menu.noProject, noProjectChosen: true)
    check(FilterText.isOn(none) && FilterText.chip(none)?.label == "No project only", "No project's chip")
    check(FilterText.chip(none)?.color == nil, "No project's chip dot is the grey of no colour")
    panel.view = .projects
    check(FilterText.menu(panel) == nil, "no filter once Projects is on, whatever the panel carries")
}

// MARK: The menus' project badges

/// A pixel of a painted badge as stored, six hex digits and its alpha: the
/// raw samples, with no colour conversion, so they are sRGB exactly when
/// the badge is (checked below).
func pixel(_ rep: NSBitmapImageRep, _ x: Int, _ y: Int) -> (hex: UInt32, alpha: Double)? {
    guard rep.samplesPerPixel == 4, rep.bitsPerSample == 8 else { return nil }
    var p = [Int](repeating: 0, count: 4)
    rep.getPixel(&p, atX: x, y: y)
    return (UInt32(p[0] << 16 | p[1] << 8 | p[2]), Double(p[3]) / 255)
}

/// Whether two colours are the same to within a step a channel.
func near(_ a: UInt32, _ b: UInt32) -> Bool {
    [16, 8, 0].allSatisfy { abs(Int((a >> $0) & 0xFF) - Int((b >> $0) & 0xFF)) <= 2 }
}

let badge = MenuBadge.image(icon: "star.fill", color: 0xD97757)
check(!badge.isTemplate, "a menu badge is not a template, so the menu keeps its colour")
check(badge.size == NSSize(width: 16, height: 16), "a menu badge is the quiet row's 16pt")
let reps = badge.representations.compactMap { $0 as? NSBitmapImageRep }
check(reps.map(\.pixelsWide).sorted() == [16, 32], "a menu badge is painted at 1x and 2x: \(reps.map(\.pixelsWide))")
check(reps.allSatisfy { $0.size == badge.size }, "each scale fills the badge's 16pt")
check(reps.allSatisfy { $0.colorSpace == .sRGB }, "each scale is tagged sRGB, as BadgeTile's face is, so no device conversion drifts it")
check(MenuBadge.image(icon: "star.fill", color: 0xD97757) === badge, "a badge is painted once and then reused, not on every redraw")
check(MenuBadge.image(icon: "star.fill", color: 0x6A9BCC) !== badge, "another colour is another badge")
check(MenuBadge.image(icon: "leaf.fill", color: 0xD97757) !== badge, "another glyph is another badge")
check(MenuBadge.centred(9.3, scale: 1) == 3, "a glyph's origin lands on a whole pixel at 1x")
check(MenuBadge.centred(9.3, scale: 2) == 3.5, "and on a whole pixel at 2x")
check(MenuBadge.centred(10, scale: 1) == 3, "a glyph that fits exactly is centred exactly")
if let rep = MenuBadge.bitmap(icon: "star.fill", color: 0xD97757, scale: 2) {
    let edge = pixel(rep, 16, 2)
    check(edge.map { near($0.hex, 0xD97757) && $0.alpha == 1 } == true, "the face is the project's own colour: \(String(describing: edge))")
    check(pixel(rep, 0, 0)?.alpha == 0, "the corner is rounded, so clear")
    let middle = pixel(rep, 16, 16)
    check(middle.map { !near($0.hex, 0xD97757) } == true, "the glyph sits in the middle: \(String(describing: middle))")
    check(middle.map { near($0.hex, BadgeInk.glyph(on: 0xD97757)) } == true, "in the ink that reads on the face")
}
if let rep = MenuBadge.bitmap(icon: "leaf.fill", color: nil, scale: 2) {
    check(MenuBadge.face(nil) == BadgeInk.fallback, "a project with no colour takes the badge grey")
    check(pixel(rep, 16, 2).map { near($0.hex, BadgeInk.fallback) } == true, "and paints it")
}
if let rep = MenuBadge.bitmap(icon: "no.such.symbol.here", color: 0x6A9BCC, scale: 2) {
    check(pixel(rep, 16, 16).map { near($0.hex, 0x6A9BCC) } == true, "a name that is no symbol leaves the bare face")
}

// The menus are drawn by cmux, across the extension's remote view: the
// badge survives being sent, colour, size and all.
if let data = try? NSKeyedArchiver.archivedData(withRootObject: badge, requiringSecureCoding: true),
    let back = try? NSKeyedUnarchiver.unarchivedObject(ofClass: NSImage.self, from: data)
{
    check(!back.isTemplate && back.size == badge.size, "a menu badge arrives across processes still not a template")
} else {
    check(false, "a menu badge archives and unarchives")
}

// MARK: Colours from a hand-written config

// A hand-typed project colour previews in its own colour, not grey, as
// the core reads it (theme::parse_hex).
check(ProjectText.hex("#D97757") == 0xD97757, "six digits read")
check(ProjectText.hex("#d75") == 0xDD7755, "three digits read doubled, not grey")
check(ProjectText.hex("#D9775780") == 0xD97757, "eight digits read, their alpha dropped, not grey")
for bad in ["D97757", "#D975", "#D9775", "#D97757A", "#D9775G", "#+97757", "#", ""] {
    check(ProjectText.hex(bad) == nil, "\(bad.debugDescription) is no colour")
}

// MARK: The Ostinato run (issue #390)

// The ostinato scene's three cards carry their runs, each in its words;
// an ended run's title takes its end in the Mac's own time, with its day
// when that is not today.
if let panel = load("ostinato") {
    var runs: [String: RunCard] = [:]
    for row in panel.lanes.flatMap(\.rows) {
        if case .card(let card) = row, let run = card.run { runs[card.wsId] = run }
    }
    check(runs.count == 3, "three cards carry a run")
    let utc = TimeZone(identifier: "UTC") ?? .current
    if let ended = runs["parked"] {
        // 999280 is 13:34:40 UTC on Monday 12 January 1970.
        let evening = Date(timeIntervalSince1970: 999_280 + 6 * 3600)
        check(RunText.title(ended, zone: utc, now: evening) == "Ostinato run ended 13:34", "the end's local time follows the title")
        let words = RunText.words(ended, zone: utc, now: evening)
        check(words.contains("1 parked") && words.contains("parked, needs a decision"), "a park shows its chip and reason")
    } else {
        check(false, "the parked card carries its run")
    }
    if let running = runs["running"] {
        check(RunText.title(running, zone: utc) == "Ostinato run, issue 2 of 3", "a run in progress keeps the core's title")
        check(running.strip?.done == 2, "the strip fills to built")
    } else {
        check(false, "the running card carries its run")
    }
    if let silent = runs["silent"] {
        check(RunText.words(silent).last == "Ostinato record unreadable at line 4", "a broken line is named last")
    } else {
        check(false, "the silent card carries its run")
    }
} else {
    check(false, "the ostinato fixture decodes")
}

// An ended run's day, as the Mac's clock and zone see it.
do {
    let utc = TimeZone(identifier: "UTC") ?? .current
    // Monday 12 January 1970, 13:34:40 UTC.
    let end = Date(timeIntervalSince1970: 999_280)
    let day: TimeInterval = 86400
    func at(_ days: Double, _ hours: Double = 0) -> Date {
        // Midnight UTC that starts the end's day, plus days and hours.
        Date(timeIntervalSince1970: 950_400 + days * day + hours * 3600)
    }
    let cases: [(Date, String, String)] = [
        (at(0, 23), "13:34", "later the same day, the time alone"),
        (at(1, 9), "yesterday 13:34", "the day before, yesterday"),
        (at(1, 0.25), "yesterday 13:34", "just past midnight is the next day, not 24 hours on"),
        (at(3, 9), "Mon 13:34", "within the week, the short weekday"),
        (at(6, 23), "Mon 13:34", "six days on, still the weekday"),
        (at(7, 1), "12 Jan", "a week on, the date, so the weekday never names today"),
        (at(48, 9), "12 Jan", "older in the same year, the date alone"),
        (at(365, 9), "12 Jan 1970", "in another year, the date and its year"),
        (end.addingTimeInterval(-3600), "13:34", "an end after now reads as today"),
    ]
    for (now, want, what) in cases {
        let got = RunText.ended(end, zone: utc, now: now)
        check(got == want, "\(what): \(got)")
    }
    // In Tokyo (UTC+9) the end is 22:34 on the 12th and 16:00 UTC is
    // 01:00 on the 13th: yesterday there, the same day in UTC.
    let tokyo = TimeZone(identifier: "Asia/Tokyo") ?? utc
    let afternoon = at(0, 16)
    check(RunText.ended(end, zone: tokyo, now: afternoon) == "yesterday 22:34", "the zone's own midnight divides the days")
    check(RunText.ended(end, zone: utc, now: afternoon) == "13:34", "the same moments in UTC fall on one day")
    // New York (UTC-5): the end is 08:34 on the 12th; 03:00 UTC on the
    // 13th is still the 12th there.
    let newYork = TimeZone(identifier: "America/New_York") ?? utc
    check(RunText.ended(end, zone: newYork, now: at(1, 3)) == "08:34", "a zone behind UTC keeps the end's day for longer")
    check(RunText.ended(end, zone: utc, now: at(1, 3)) == "yesterday 13:34", "while UTC has moved on a day")
    // September keeps three letters: 12 September 2025, 10:00 UTC, read
    // a month on.
    let september = Date(timeIntervalSince1970: 1_757_671_200)
    let october = september.addingTimeInterval(30 * day)
    check(RunText.ended(september, zone: utc, now: october) == "12 Sep", "September as Sep, not Sept")
    check(RunText.ended(september, zone: utc, now: october.addingTimeInterval(4 * day)) == "12 Sep", "a later October day the same")
    // London's clocks go forward at 01:00 on Sunday 29 March 2026: an
    // end at 23:30 on the Saturday reads yesterday at 00:30 on the
    // Sunday, and Sat once the 23 hour day has passed.
    let london = TimeZone(identifier: "Europe/London") ?? utc
    let saturday = Date(timeIntervalSince1970: 1_774_740_600)
    check(RunText.ended(saturday, zone: london, now: saturday.addingTimeInterval(3600)) == "yesterday 23:30", "past midnight before the clocks change")
    check(RunText.ended(saturday, zone: london, now: saturday.addingTimeInterval(24.5 * 3600)) == "Sat 23:30", "two days on across the short day")
}


// MARK: The Loops section (issue #453)

if let panel = load("ostinato") {
    check(panel.loopsAfter.map { LoopText.spot(panel) == .after($0) } ?? false, "the section follows the lane the core names")
    check(panel.lanes.first.map { LoopText.spot(panel) == .after($0.key) } ?? false, "which is the first lane")
    var none = panel
    none.loopsAfter = nil
    check(LoopText.spot(none) == .top, "with no lane named it goes at the top")
    none.loopsAfter = "no-such-lane"
    check(LoopText.spot(none) == .top, "a lane the panel does not draw puts it at the top, never nowhere")
    none.loops = []
    check(LoopText.spot(none) == nil, "no loop, no section")
    check(LoopText.pill(panel.loops) == PillColors(bg: .clayCount, fg: .clayText), "a loop asking tints the count clay")
    let calm = panel.loops.filter { $0.kind != .asking }
    check(LoopText.pill(calm) == PillColors(bg: .blueCount, fg: .blueText), "one running tints it blue")
    let ended = panel.loops.prefix(1).map { row -> LoopRow in
        var row = row
        row.kind = .ended
        return row
    }
    check(ended.count == 1 && LoopText.pill(ended) == PillColors(bg: .countBg, fg: .metaText), "only ended leaves it grey")
    if let asking = panel.loops.first(where: { $0.kind == .asking }), let park = asking.parks.first {
        let words = LoopText.words(asking)
        check(words.first == asking.project && words.contains(asking.status), "a loop's card opens with its project and status")
        check(LoopText.parkHead(park) == "app-two#39 needs a decision, waiting 13m", "a park says what and how long")
        check(park.unannounced && words.contains(Words.ownerNotTold), "an unannounced park warns")
        check(words.contains(park.question) && words.contains("osti answer --issue 39"), "the whole question and the core's answer line")
        var quiet = park
        quiet.unannounced = false
        quiet.copy = nil
        quiet.waited = ""
        var row = asking
        row.parks = [quiet]
        let plain = LoopText.words(row)
        check(!plain.contains(Words.ownerNotTold) && !plain.contains(Words.copy), "no warning when told, no copy without a line")
        check(LoopText.parkHead(quiet) == "app-two#39 needs a decision", "no wait, no waiting words")
    } else {
        check(false, "the ostinato scene has an asking loop with a park")
    }
} else {
    check(false, "ostinato decodes")
}
if let panel = load("projects") {
    check(LoopText.spot(panel) == nil, "Projects draws no Loops section")
}
let issue = LoopIssue(item: "app-two#41", number: 41, stage: "Built", attempt: 1, ink: .blueText, url: nil)
check(LoopText.label(issue) == "#41" && LoopText.stage(issue) == "Built", "an issue reads by its number and stage")
var retried = issue
retried.attempt = 2
check(LoopText.stage(retried) == "Built, attempt 2", "a later attempt says which")
var unnumbered = issue
unnumbered.number = nil
unnumbered.item = "app-two-notes"
check(LoopText.label(unnumbered) == "app-two-notes", "an issue with no number reads by its key")
for (word, pinned) in [(Words.loops, "Loops"), (Words.copy, "Copy"), (Words.copied, "Copied"),
                       (Words.ownerNotTold, "Owner not told on the issue"), (Words.attempt, "attempt"), (Words.waitingFor, "waiting")] {
    check(word == pinned, "the Loops section's \"\(pinned)\"")
}

exit(failures == 0 ? 0 : 1)
