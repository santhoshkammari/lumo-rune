import SwiftUI

/// Diff colours: the only colour on the neutral canvas, kept soft.
enum Diff {
    static let added = Color(uiColor: Slack.rgb(0x3FB950))
    static let removed = Color(uiColor: Slack.rgb(0xF85149))
}

/// One file's slice of a unified diff.
struct FilePatch: Identifiable, Hashable {
    let path: String
    let lines: [String]

    var id: String { path }
    var name: String { (path as NSString).lastPathComponent }
    var folder: String { (path as NSString).deletingLastPathComponent }
    var added: Int { lines.count { $0.hasPrefix("+") && !$0.hasPrefix("+++") } }
    var removed: Int { lines.count { $0.hasPrefix("-") && !$0.hasPrefix("---") } }

    static func split(_ patch: String) -> [FilePatch] {
        var files: [FilePatch] = []
        var path = ""
        var lines: [String] = []
        for line in patch.split(separator: "\n", omittingEmptySubsequences: false).map(String.init) {
            if line.hasPrefix("diff --git ") {
                if !lines.isEmpty { files.append(FilePatch(path: path, lines: lines)) }
                path = line.components(separatedBy: " b/").last ?? line
                lines = []
            } else if !path.isEmpty {
                lines.append(line)
            }
        }
        if !lines.isEmpty { files.append(FilePatch(path: path, lines: lines)) }
        return files
    }
}

/// A PR's files as a plain list: name, folder, and +/− counts.
struct PatchFilesView: View {
    let title: String
    let files: [FilePatch]

    var body: some View {
        let added = files.reduce(0) { $0 + $1.added }
        let removed = files.reduce(0) { $0 + $1.removed }
        List {
            ForEach(files) { file in
                NavigationLink(value: file) {
                    HStack(spacing: 12) {
                        VStack(alignment: .leading, spacing: 2) {
                            Text(file.name).font(.body.weight(.semibold)).foregroundStyle(Slack.strong).lineLimit(1)
                            if !file.folder.isEmpty {
                                Text(file.folder).font(.caption.monospaced()).foregroundStyle(Slack.muted).lineLimit(1).truncationMode(.head)
                            }
                        }
                        Spacer(minLength: 4)
                        Text("+\(file.added)").font(.footnote.monospaced().weight(.semibold)).foregroundStyle(Diff.added)
                        Text("−\(file.removed)").font(.footnote.monospaced().weight(.semibold)).foregroundStyle(Diff.removed)
                    }
                    .padding(.vertical, 2)
                }
                .listRowBackground(Slack.background)
                .listRowSeparatorTint(Slack.line)
            }
        }
        .listStyle(.plain)
        .scrollContentBackground(.hidden)
        .slackCanvas()
        .toolbar(.hidden, for: .tabBar)
        .navigationTitle(title)
        .navigationSubtitle("\(Slackish.plural(files.count, "file")) · +\(added) −\(removed)")
        .navigationBarTitleDisplayMode(.inline)
    }
}

/// A unified diff, line by line, full width, wrapped or scrolled sideways.
struct DiffText: View {
    let lines: [String]
    @AppStorage("wrapDiff") private var wrap = true
    private let limit = 4000

    var body: some View {
        GeometryReader { geo in
            ScrollView(wrap ? .vertical : [.vertical, .horizontal]) {
                LazyVStack(alignment: .leading, spacing: 0) {
                    ForEach(Array(lines.prefix(limit).enumerated()), id: \.offset) { _, line in
                        Text(line.isEmpty ? " " : line)
                            .font(.system(size: 12, design: .monospaced))
                            .foregroundStyle(foreground(line))
                            .fixedSize(horizontal: !wrap, vertical: true)
                            .padding(.horizontal, 12).padding(.vertical, line.hasPrefix("@@") ? 6 : 1.5)
                            .frame(minWidth: geo.size.width, maxWidth: wrap ? geo.size.width : .infinity, alignment: .leading)
                            .background(background(line))
                    }
                    if lines.count > limit {
                        Text("… \(lines.count - limit) more lines").font(.caption).foregroundStyle(Slack.muted).padding()
                    }
                }
                .textSelection(.enabled)
            }
        }
        .toolbar {
            Button(wrap ? "Don't wrap" : "Wrap lines", systemImage: wrap ? "arrow.left.and.right.text.vertical" : "text.word.spacing") {
                wrap.toggle()
            }
        }
    }

    private func foreground(_ line: String) -> Color {
        if line.hasPrefix("@@") || line.hasPrefix("+++") || line.hasPrefix("---") || line.hasPrefix("index ") { return Slack.muted }
        return Slack.text
    }

    private func background(_ line: String) -> Color {
        if line.hasPrefix("+") && !line.hasPrefix("+++") { return Diff.added.opacity(0.14) }
        if line.hasPrefix("-") && !line.hasPrefix("---") { return Diff.removed.opacity(0.14) }
        if line.hasPrefix("@@") { return Slack.raised }
        return .clear
    }
}

struct FilePatchView: View {
    let file: FilePatch

    var body: some View {
        DiffText(lines: file.lines)
            .slackCanvas()
            .toolbar(.hidden, for: .tabBar)
            .navigationTitle(file.name)
            .navigationBarTitleDisplayMode(.inline)
    }
}
