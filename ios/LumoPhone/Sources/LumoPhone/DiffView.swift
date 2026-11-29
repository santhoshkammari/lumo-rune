import SwiftUI

/// One file's slice of a unified diff.
struct FilePatch: Identifiable, Hashable {
    let path: String
    let lines: [String]

    var id: String { path }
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

/// Files of a patch with their +/- counts; tap one to read it.
struct PatchFilesList: View {
    let files: [FilePatch]

    var body: some View {
        if files.isEmpty {
            Text("No changes").foregroundStyle(.secondary)
        }
        ForEach(files) { file in
            NavigationLink(value: file) {
                HStack {
                    Image(systemName: "doc.text").foregroundStyle(.secondary)
                    Text(file.path).font(.callout.monospaced()).lineLimit(1).truncationMode(.head)
                    Spacer()
                    Text("+\(file.added)").font(.caption.monospaced()).foregroundStyle(.green)
                    Text("−\(file.removed)").font(.caption.monospaced()).foregroundStyle(.red)
                }
            }
        }
    }
}

/// A unified diff, line by line, coloured like the desktop's.
struct DiffText: View {
    let lines: [String]
    private let limit = 4000

    var body: some View {
        ScrollView([.vertical, .horizontal]) {
            LazyVStack(alignment: .leading, spacing: 0) {
                ForEach(Array(lines.prefix(limit).enumerated()), id: \.offset) { _, line in
                    Text(line.isEmpty ? " " : line)
                        .font(.system(size: 12, design: .monospaced))
                        .foregroundStyle(foreground(line))
                        .padding(.horizontal, 10).padding(.vertical, 1)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .background(background(line))
                }
                if lines.count > limit {
                    Text("… \(lines.count - limit) more lines").font(.caption).foregroundStyle(.secondary).padding()
                }
            }
            .textSelection(.enabled)
        }
    }

    private func foreground(_ line: String) -> Color {
        if line.hasPrefix("@@") { return .blue }
        if line.hasPrefix("+++") || line.hasPrefix("---") || line.hasPrefix("index ") { return .secondary }
        return .primary
    }

    private func background(_ line: String) -> Color {
        if line.hasPrefix("+") && !line.hasPrefix("+++") { return .green.opacity(0.14) }
        if line.hasPrefix("-") && !line.hasPrefix("---") { return .red.opacity(0.14) }
        if line.hasPrefix("@@") { return .blue.opacity(0.08) }
        return .clear
    }
}

struct FilePatchView: View {
    let file: FilePatch

    var body: some View {
        DiffText(lines: file.lines)
            .navigationTitle((file.path as NSString).lastPathComponent)
            .navigationBarTitleDisplayMode(.inline)
    }
}
