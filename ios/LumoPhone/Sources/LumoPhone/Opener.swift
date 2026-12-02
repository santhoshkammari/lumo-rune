import PDFKit
import SafariServices
import SwiftUI
import UIKit

/// Something tapped in a message that opens full screen: a laptop path or a web link.
struct Opening: Identifiable, Equatable {
    let id = UUID()
    var path: String?
    var url: URL?
}

/// `GET /api/open` for any absolute path an agent mentions.
struct OpenedFile: Decodable, Sendable {
    struct Entry: Decodable, Sendable, Hashable { let name: String; let dir: Bool }
    let name: String
    let path: String
    let mime: String
    let kind: String
    var size: Int?
    var data: String?
    var text: String?
    var truncated: Bool?
    var entries: [Entry]?
}

struct Uploaded: Decodable, Sendable { let path: String }

enum Linkify {
    static let scheme = "lumo-open"

    /// Laptop paths: `/home/…`, `/tmp/…`, `~/…`, at least one folder deep.
    nonisolated(unsafe) static let pathPattern = /(?:~|\/home|\/tmp)\/[A-Za-z0-9_.\-@+%\/]+/

    static func url(for path: String) -> URL? {
        var c = URLComponents()
        c.scheme = scheme
        c.host = "open"
        c.queryItems = [URLQueryItem(name: "path", value: path)]
        return c.url
    }

    static func path(from url: URL) -> String? {
        guard url.scheme == scheme else { return nil }
        return URLComponents(url: url, resolvingAgainstBaseURL: false)?.queryItems?.first { $0.name == "path" }?.value
    }

    /// Marks every laptop path in already-styled text as a tappable link.
    static func paths(in s: inout AttributedString) {
        let plain = String(s.characters)
        var from = s.startIndex
        for match in plain.matches(of: pathPattern) {
            var p = String(match.output)
            while let last = p.last, ".,:;)".contains(last) { p.removeLast() }
            guard p.count > 6, let r = s[from...].range(of: p), s[r].link == nil else { continue }
            s[r].link = url(for: p)
            s[r].underlineStyle = .single
            from = r.upperBound
        }
    }

    /// Image files an agent names inline (`/home/…/shot.png`), shown as thumbnails under the reply.
    static func mentionedImages(in text: String) -> [String] {
        var seen: [String] = []
        for m in text.matches(of: pathPattern) {
            var p = String(m.output)
            while let last = p.last, ".,:;)".contains(last) { p.removeLast() }
            let ext = (p as NSString).pathExtension.lowercased()
            if ["png", "jpg", "jpeg", "gif", "webp", "heic"].contains(ext) && !seen.contains(p) { seen.append(p) }
        }
        return Array(seen.prefix(6))
    }

    /// Splits `![name](/path)` image lines out of a message body.
    static func images(in text: String) -> (text: String, images: [String]) {
        var keep: [String] = []
        var images: [String] = []
        for line in text.components(separatedBy: "\n") {
            let t = line.trimmingCharacters(in: .whitespaces)
            if t.hasPrefix("!["), let open = t.range(of: "]("), t.hasSuffix(")") {
                let p = String(t[open.upperBound..<t.index(before: t.endIndex)])
                if p.hasPrefix("/") || p.hasPrefix("~") { images.append(p); continue }
            }
            keep.append(line)
        }
        return (keep.joined(separator: "\n").trimmingCharacters(in: .whitespacesAndNewlines), images)
    }
}

extension View {
    /// Taps on links inside messages: laptop paths and web pages open full screen in the app.
    func opensLinks(_ model: AppModel) -> some View {
        environment(\.openURL, OpenURLAction { url in
            if let p = Linkify.path(from: url) {
                model.opening = Opening(path: p)
                return .handled
            }
            if url.scheme == "http" || url.scheme == "https" {
                model.opening = Opening(url: url)
                return .handled
            }
            return .systemAction
        })
    }
}

/// Small decoded-image cache shared by thumbnails and the viewer.
@MainActor enum ImageStore {
    static var cache: [String: UIImage] = [:]

    static func load(_ path: String, with lumo: Lumo) async -> UIImage? {
        if let hit = cache[path] { return hit }
        guard let f: OpenedFile = try? await lumo.get("/api/open", ["path": path]),
              let b64 = f.data, let data = Data(base64Encoded: b64), let img = UIImage(data: data) else { return nil }
        if cache.count > 60 { cache.removeAll() }
        cache[path] = img
        return img
    }
}

/// A tiny tappable image in a message.
struct AttachmentThumb: View {
    @Environment(AppModel.self) private var model
    let path: String
    var size: CGFloat = 76
    @State private var image: UIImage?
    @State private var failed = false

    var body: some View {
        Button { model.opening = Opening(path: path) } label: {
            ZStack {
                if let image {
                    Image(uiImage: image).resizable().scaledToFill()
                } else {
                    Slack.raised
                    Image(systemName: failed ? "photo.badge.exclamationmark" : "photo").foregroundStyle(Slack.muted)
                }
            }
            .frame(width: size, height: size)
            .clipShape(.rect(cornerRadius: 12, style: .continuous))
            .overlay(RoundedRectangle(cornerRadius: 12, style: .continuous).strokeBorder(Slack.line))
        }
        .buttonStyle(.plain)
        .task(id: path) {
            image = await ImageStore.load(path, with: model.lumo)
            failed = image == nil
        }
        .accessibilityLabel("Attached image")
    }
}

/// Full-screen viewer for whatever was tapped.
struct OpenerView: View {
    @Environment(AppModel.self) private var model
    @Environment(\.dismiss) private var dismiss
    let opening: Opening

    var body: some View {
        if let url = opening.url {
            SafariView(url: url).ignoresSafeArea()
        } else if let path = opening.path {
            NavigationStack {
                FileOpenView(path: path)
                    .toolbar {
                        ToolbarItem(placement: .cancellationAction) {
                            Button("Done", systemImage: "xmark") { dismiss() }
                        }
                    }
            }
            .tint(Slack.strong)
        }
    }
}

struct SafariView: UIViewControllerRepresentable {
    let url: URL
    func makeUIViewController(context: Context) -> SFSafariViewController { SFSafariViewController(url: url) }
    func updateUIViewController(_ vc: SFSafariViewController, context: Context) {}
}

struct PDFBox: UIViewRepresentable {
    let data: Data
    func makeUIView(context: Context) -> PDFView {
        let v = PDFView()
        v.autoScales = true
        v.document = PDFDocument(data: data)
        return v
    }
    func updateUIView(_ v: PDFView, context: Context) {}
}

/// One laptop path: image (pinch to zoom), PDF, text with line numbers, or a folder to walk.
struct FileOpenView: View {
    @Environment(AppModel.self) private var model
    let path: String
    @State private var file: OpenedFile?
    @State private var error: String?
    @State private var zoom: CGFloat = 1
    @State private var wrap = false

    var body: some View {
        Group {
            if let file {
                content(file)
            } else if let error {
                ContentUnavailableView("Can't open", systemImage: "doc.questionmark", description: Text(error))
            } else {
                ProgressView()
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(Slack.background)
        .navigationTitle(file?.name ?? (path as NSString).lastPathComponent)
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            ToolbarItem(placement: .primaryAction) {
                Menu {
                    Button("Copy path", systemImage: "doc.on.doc") { UIPasteboard.general.string = file?.path ?? path }
                    if file?.kind == "text" {
                        Toggle("Wrap lines", systemImage: "text.word.spacing", isOn: $wrap)
                        Button("Copy text", systemImage: "doc.plaintext") { UIPasteboard.general.string = file?.text }
                    }
                    if file?.kind == "image", let img = ImageStore.cache[file?.path ?? path] ?? decoded {
                        ShareLink(item: Image(uiImage: img), preview: SharePreview(file?.name ?? "Image", image: Image(uiImage: img)))
                    }
                } label: { Image(systemName: "ellipsis") }
            }
        }
        .task(id: path) { await load() }
    }

    private var decoded: UIImage? {
        file?.data.flatMap { Data(base64Encoded: $0) }.flatMap(UIImage.init(data:))
    }

    @ViewBuilder private func content(_ f: OpenedFile) -> some View {
        switch f.kind {
        case "image":
            if let img = decoded {
                ScrollView([.horizontal, .vertical]) {
                    Image(uiImage: img).resizable().scaledToFit()
                        .frame(width: UIScreen.main.bounds.width * zoom)
                }
                .gesture(MagnifyGesture().onChanged { zoom = max(1, min(6, $0.magnification)) })
                .onTapGesture(count: 2) { withAnimation { zoom = zoom > 1 ? 1 : 2.5 } }
                .background(.black)
            }
        case "pdf":
            if let d = f.data.flatMap({ Data(base64Encoded: $0) }) { PDFBox(data: d) }
        case "text":
            textView(f.text ?? "", truncated: f.truncated == true)
        case "folder":
            List(f.entries ?? [], id: \.self) { e in
                NavigationLink {
                    FileOpenView(path: (f.path as NSString).appendingPathComponent(e.name))
                } label: {
                    Label(e.name, systemImage: e.dir ? "folder.fill" : "doc.text")
                        .foregroundStyle(Slack.strong)
                }
            }
            .listStyle(.plain)
        default:
            ContentUnavailableView(f.name, systemImage: "doc", description: Text("Binary file, \((f.size ?? 0) / 1024) KB. It can't be shown here."))
        }
    }

    private func textView(_ text: String, truncated: Bool) -> some View {
        let lines = text.components(separatedBy: "\n")
        let gutter = CGFloat(String(lines.count).count) * 8 + 10
        let rows = LazyVStack(alignment: .leading, spacing: 0) {
            ForEach(lines.indices, id: \.self) { i in
                HStack(alignment: .top, spacing: 8) {
                    Text("\(i + 1)").foregroundStyle(Slack.muted).frame(width: gutter, alignment: .trailing)
                    Text(lines[i].isEmpty ? " " : lines[i]).foregroundStyle(Slack.text)
                        .fixedSize(horizontal: !wrap, vertical: true)
                }
                .font(.system(size: 12, design: .monospaced))
                .padding(.vertical, 1)
            }
            if truncated {
                Text("Showing the first 400 KB.").font(.caption).foregroundStyle(Slack.muted).padding()
            }
        }
        .textSelection(.enabled)
        .padding(12)
        return ScrollView(wrap ? .vertical : [.vertical, .horizontal]) { rows }
    }

    private func load() async {
        do {
            file = try await model.lumo.get("/api/open", ["path": path])
            if let img = decoded { ImageStore.cache[path] = img }
        } catch {
            self.error = error.localizedDescription
        }
    }
}

/// Shrinks a photo to a sensible size and uploads it; returns the laptop path.
@MainActor func uploadImage(_ image: UIImage, with lumo: Lumo) async throws -> String {
    let maxSide: CGFloat = 1800
    let scale = min(1, maxSide / max(image.size.width, image.size.height))
    let size = CGSize(width: image.size.width * scale, height: image.size.height * scale)
    let small = UIGraphicsImageRenderer(size: size).image { _ in image.draw(in: CGRect(origin: .zero, size: size)) }
    guard let jpg = small.jpegData(compressionQuality: 0.8) else { throw URLError(.cannotDecodeContentData) }
    let up: Uploaded = try await lumo.post("/api/uploads", ["name": "photo.jpg", "data": jpg.base64EncodedString()])
    ImageStore.cache[up.path] = small
    return up.path
}
