import SwiftUI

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

/// The five green/red squares GitHub draws next to a file.
struct DiffStatBlocks: View {
    let added: Int
    let removed: Int

    var body: some View {
        let total = max(added + removed, 1)
        let green = added == 0 ? 0 : max(1, Int((Double(added) / Double(total) * 5).rounded()))
        let red = removed == 0 ? 0 : min(5 - green, max(1, Int((Double(removed) / Double(total) * 5).rounded())))
        HStack(spacing: 2) {
            ForEach(0..<5, id: \.self) { i in
                RoundedRectangle(cornerRadius: 1.5)
                    .fill(i < green ? Theme.open : i < green + red ? Theme.closed : Color.secondary.opacity(0.25))
                    .frame(width: 7, height: 7)
            }
        }
    }
}

/// All files in a PR, GitHub mobile style.
struct PatchFilesView: View {
    let title: String
    let files: [FilePatch]

    var body: some View {
        List {
            Section {
                ForEach(files) { file in
                    NavigationLink(value: file) {
                        VStack(alignment: .leading, spacing: 4) {
                            Text(file.name).font(.callout.weight(.semibold))
                            HStack(spacing: 8) {
                                if !file.folder.isEmpty {
                                    Text(file.folder).font(.caption.monospaced()).foregroundStyle(.secondary).lineLimit(1).truncationMode(.head)
                                }
                                Spacer()
                                Text("+\(file.added)").font(.caption.monospaced().weight(.semibold)).foregroundStyle(Theme.open)
                                Text("−\(file.removed)").font(.caption.monospaced().weight(.semibold)).foregroundStyle(Theme.closed)
                                DiffStatBlocks(added: file.added, removed: file.removed)
                            }
                        }
                    }
                }
            } header: {
                let added = files.reduce(0) { $0 + $1.added }
                let removed = files.reduce(0) { $0 + $1.removed }
                Text("\(files.count) files  ·  +\(added)  −\(removed)")
            }
        }
        .canvas()
        .navigationTitle(title)
        .navigationBarTitleDisplayMode(.inline)
    }
}

/// A unified diff, line by line, full width, wrapped or scrolled sideways.
struct DiffText: View {
    @Environment(\.accent) private var accent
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
                            .padding(.horizontal, 12).padding(.vertical, 1.5)
                            .frame(minWidth: geo.size.width, maxWidth: wrap ? geo.size.width : .infinity, alignment: .leading)
                            .background(background(line))
                    }
                    if lines.count > limit {
                        Text("… \(lines.count - limit) more lines").font(.caption).foregroundStyle(.secondary).padding()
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
        if line.hasPrefix("@@") { return accent }
        if line.hasPrefix("+++") || line.hasPrefix("---") || line.hasPrefix("index ") { return .secondary }
        return .primary
    }

    private func background(_ line: String) -> Color {
        if line.hasPrefix("+") && !line.hasPrefix("+++") { return Theme.open.opacity(0.15) }
        if line.hasPrefix("-") && !line.hasPrefix("---") { return Theme.closed.opacity(0.15) }
        if line.hasPrefix("@@") { return accent.opacity(0.08) }
        return .clear
    }
}

struct FilePatchView: View {
    let file: FilePatch

    var body: some View {
        DiffText(lines: file.lines)
            .canvas()
            .navigationTitle(file.name)
            .navigationBarTitleDisplayMode(.inline)
    }
}
