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


/// A text file from the laptop: Markdown opens rendered (Preview), with Source one tap away;
/// everything else is code with line numbers.
struct TextFileBody: View {
    let text: String
    let path: String
    let truncated: Bool
    @State private var source = false

    static func isMarkdown(_ path: String) -> Bool {
        ["md", "markdown", "mdx"].contains((path as NSString).pathExtension.lowercased())
    }

    var body: some View {
        if Self.isMarkdown(path) {
            Group {
                if source {
                    CodeLines(text: text, truncated: truncated)
                } else {
                    ScrollView {
                        MarkdownText(text: text)
                            .padding(.horizontal, 18).padding(.vertical, 14)
                            .frame(maxWidth: .infinity, alignment: .leading)
                        if truncated {
                            Text("Only the start of this file is shown.").font(.footnote).foregroundStyle(Slack.muted).padding(.bottom, 20)
                        }
                    }
                    .foregroundStyle(Slack.strong)
                }
            }
            .toolbar {
                ToolbarItem(placement: .principal) {
                    Picker("View", selection: $source) {
                        Text("Preview").tag(false)
                        Text("Source").tag(true)
                    }
                    .pickerStyle(.segmented).frame(width: 180)
                }
            }
        } else {
            CodeLines(text: text, truncated: truncated)
        }
    }
}
