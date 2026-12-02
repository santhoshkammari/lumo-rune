import SwiftUI

/// Code viewer settings, shared by the Code tab and the full-screen file opener.
enum CodeKey {
    static let wrap = "code.wrap"
    static let size = "code.size"
    static let numbers = "code.numbers"
}

/// A file's text with line numbers, pinned to the top-left. Wraps by default so it reads on a phone;
/// with wrap off it scrolls sideways instead.
struct CodeLines: View {
    let text: String
    var truncated = false
    @AppStorage(CodeKey.wrap) private var wrap = true
    @AppStorage(CodeKey.size) private var size = 12.0
    @AppStorage(CodeKey.numbers) private var numbers = true

    var body: some View {
        let lines = text.components(separatedBy: "\n")
        let gutter = CGFloat(String(lines.count).count) * size * 0.62 + 4
        GeometryReader { geo in
            ScrollView(wrap ? .vertical : [.vertical, .horizontal]) {
                LazyVStack(alignment: .leading, spacing: 0) {
                    ForEach(lines.indices, id: \.self) { i in
                        HStack(alignment: .firstTextBaseline, spacing: 8) {
                            if numbers {
                                Text("\(i + 1)").foregroundStyle(Slack.muted).frame(width: gutter, alignment: .trailing)
                            }
                            Text(lines[i].isEmpty ? " " : lines[i]).foregroundStyle(Slack.text)
                                .fixedSize(horizontal: !wrap, vertical: true)
                                .frame(maxWidth: wrap ? .infinity : nil, alignment: .leading)
                        }
                        .font(.system(size: size, design: .monospaced))
                        .padding(.vertical, 1)
                    }
                    if truncated {
                        Text("Showing the first 400 KB.").font(.caption).foregroundStyle(Slack.muted).padding(.top, 8)
                    }
                }
                .textSelection(.enabled)
                .padding(12)
                .frame(minWidth: geo.size.width, alignment: .topLeading)
            }
            .defaultScrollAnchor(.topLeading)
        }
    }
}

/// Wrap, text size and line numbers, for a toolbar menu.
struct CodeLinesOptions: View {
    @AppStorage(CodeKey.wrap) private var wrap = true
    @AppStorage(CodeKey.size) private var size = 12.0
    @AppStorage(CodeKey.numbers) private var numbers = true

    var body: some View {
        Toggle("Wrap lines", systemImage: "text.word.spacing", isOn: $wrap)
        Toggle("Line numbers", systemImage: "list.number", isOn: $numbers)
        ControlGroup {
            Button("Smaller", systemImage: "textformat.size.smaller") { size = max(9, size - 1) }
            Button("Bigger", systemImage: "textformat.size.larger") { size = min(20, size + 1) }
        } label: { Text("Text size \(Int(size))") }
    }
}
