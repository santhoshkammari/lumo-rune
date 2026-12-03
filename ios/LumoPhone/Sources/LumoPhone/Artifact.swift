import SwiftUI
import UIKit
import WebKit

/// Generated UI in chat: an agent writes a self-contained `.html` (or `.svg`) file on the laptop and
/// names its path in a reply. The reply is cut at that line and the page is drawn right there, as
/// part of the message: no file name, no frame, transparent, as tall as its content, and the text
/// carries on below it. When the agent edits the file, the new version loads off screen and swaps
/// in on one frame, so it never blanks or flashes.
enum Artifacts {
    static let extensions: Set<String> = ["html", "htm", "svg"]

    /// `.html`/`.svg` paths an agent names in a reply, in order, without repeats.
    static func mentioned(in text: String) -> [String] {
        var seen: [String] = []
        for m in text.matches(of: Linkify.pathPattern) {
            var p = String(m.output)
            while let last = p.last, ".,:;)".contains(last) { p.removeLast() }
            if extensions.contains((p as NSString).pathExtension.lowercased()) && !seen.contains(p) { seen.append(p) }
        }
        return Array(seen.prefix(3))
    }

    /// A reply cut into its text and the pages it names, in reading order. The line that names a
    /// page loses the path; the page goes right after that line.
    /// Paths inside code fences stay text. At most three pages per reply; later mentions are dropped.
    enum Segment: Hashable {
        case text(String)
        case page(String)
    }

    static func segments(_ text: String) -> [Segment] {
        var out: [Segment] = []
        var buffer: [String] = []
        var pages: [String] = []
        var fenced = false
        func flush() {
            let t = buffer.joined(separator: "\n").trimmingCharacters(in: .newlines)
            if !t.trimmingCharacters(in: .whitespaces).isEmpty { out.append(.text(t)) }
            buffer = []
        }
        for raw in text.components(separatedBy: "\n") {
            if raw.trimmingCharacters(in: .whitespaces).hasPrefix("```") { fenced.toggle() }
            let found = fenced ? [] : mentioned(in: raw)
            guard !found.isEmpty else { buffer.append(raw); continue }
            let rest = strip(found, from: raw)
            if !rest.isEmpty { buffer.append(rest) }
            let new = found.filter { !pages.contains($0) }.prefix(max(0, 3 - pages.count))
            guard !new.isEmpty else { continue }
            flush()
            for p in new { pages.append(p); out.append(.page(p)) }
        }
        flush()
        return out
    }

    /// The line without the page paths, their backticks or `[label](path)` wrappers; a line that
    /// was only the path (a bullet, an arrow) disappears.
    private static func strip(_ paths: [String], from line: String) -> String {
        var l = line
        for p in paths {
            let e = NSRegularExpression.escapedPattern(for: p)
            l = l.replacingOccurrences(of: "\\[([^\\]]*)\\]\\(<?\(e)>?\\)", with: "$1", options: .regularExpression)
            l = l.replacingOccurrences(of: "`\(e)`", with: "", options: .regularExpression)
            l = l.replacingOccurrences(of: e, with: "", options: .regularExpression)
        }
        l = l.replacingOccurrences(of: "\\(\\s*\\)|\\s+([.,;:])", with: "$1", options: .regularExpression)
        l = l.replacingOccurrences(of: "(?<=\\S) {2,}", with: " ", options: .regularExpression)
        let bare = l.trimmingCharacters(in: CharacterSet(charactersIn: " \t-*•>:.,;→"))
        return bare.isEmpty ? "" : l.replacingOccurrences(of: "\\s+$", with: "", options: .regularExpression)
    }

    /// One origin for every page, so `localStorage` (a chess position, slider values) survives a swap.
    static func baseURL(_ path: String) -> URL? {
        URL(string: "https://artifact.lumo.local/")?.appendingPathComponent((path as NSString).lastPathComponent)
    }

    /// The document to load: SVG is wrapped so it scales to the width. An inline page keeps its
    /// own background — the app's black chat behind a light page would erase its text. A page that
    /// wants to blend sets `background:transparent` itself; inline only drops the minimum height.
    static func document(_ text: String, path: String, inline: Bool) -> String {
        guard (path as NSString).pathExtension.lowercased() == "svg" else {
            guard inline else { return text }
            return text + "<style>html,body{min-height:0!important}</style>"
        }
        return """
        <!doctype html><meta name="viewport" content="width=device-width,initial-scale=1">
        <style>html,body{margin:0;background:transparent}body{display:grid;place-items:center}svg{max-width:100%;height:auto}</style>
        \(text)
        """
    }

    /// Posts the page's content height whenever it changes, so the message can grow to fit it.
    static let measure = """
    (function(){var last=0;function s(){var h=Math.ceil(Math.max(document.body?document.body.scrollHeight:0,document.documentElement.getBoundingClientRect().height));if(h&&h!==last){last=h;window.webkit.messageHandlers.height.postMessage(h)}}
    new ResizeObserver(s).observe(document.documentElement);addEventListener('load',s);setTimeout(s,50);setTimeout(s,400);s()})();
    """

    /// Shared by every artifact web view: in-memory only, nothing written to the phone.
    @MainActor static let store = WKWebsiteDataStore.nonPersistent()
}

/// Polls one laptop file and hands out its text whenever it changes.
@MainActor @Observable final class ArtifactSource {
    var text: String?
    var error: String?
    private var modified = 0
    private var lastText = ""

    func refresh(_ path: String, with lumo: Lumo) async {
        do {
            let f: OpenedFile = try await lumo.get("/api/open", ["path": path])
            guard f.kind == "text", let t = f.text else { error = "Not a page"; return }
            error = nil
            // Only assign on a real change so the web view isn't asked to reload.
            if (f.modified ?? 0) != modified || t != lastText {
                modified = f.modified ?? 0
                if t != lastText { lastText = t; text = t }
            }
        } catch {
            if text == nil { self.error = error.localizedDescription }
        }
    }

    /// Re-reads the file every ~1.5 s while the view is on screen.
    func watch(_ path: String, with lumo: Lumo) async {
        while !Task.isCancelled {
            await refresh(path, with: lumo)
            try? await Task.sleep(for: .milliseconds(1500))
        }
    }
}

/// Two web views stacked: the visible one keeps running while the next version loads behind it,
/// then they trade places once it has painted. No blank frame, no spinner on edits.
struct ArtifactWeb: UIViewRepresentable {
    let html: String
    let path: String
    /// In a message: no scrolling of its own, clipped to a card, and `onHeight` sizes it to its content.
    var inline = false
    var onHeight: (@MainActor (CGFloat) -> Void)?

    func makeCoordinator() -> Coordinator { Coordinator() }

    func makeUIView(context: Context) -> UIView {
        let box = UIView()
        box.backgroundColor = .clear
        box.clipsToBounds = true
        if inline {
            // A page that paints its own background reads as an inset card, not a square block.
            box.layer.cornerRadius = 14
            box.layer.cornerCurve = .continuous
        }
        context.coordinator.box = box
        context.coordinator.inline = inline
        context.coordinator.onHeight = onHeight
        context.coordinator.show(html, path: path)
        return box
    }

    func updateUIView(_ box: UIView, context: Context) {
        context.coordinator.onHeight = onHeight
        context.coordinator.show(html, path: path)
    }

    static func dismantleUIView(_ box: UIView, coordinator: Coordinator) {
        for web in [coordinator.front, coordinator.back].compactMap({ $0 }) {
            web.stopLoading()
            web.configuration.userContentController.removeAllScriptMessageHandlers()
        }
    }

    /// WebKit keeps its message handler alive; this keeps the coordinator out of that cycle.
    final class WeakHandler: NSObject, WKScriptMessageHandler {
        weak var target: Coordinator?
        init(_ target: Coordinator) { self.target = target }
        func userContentController(_ c: WKUserContentController, didReceive message: WKScriptMessage) {
            guard let h = message.body as? NSNumber else { return }
            MainActor.assumeIsolated { target?.measured(message.webView, CGFloat(truncating: h)) }
        }
    }

    @MainActor final class Coordinator: NSObject, WKNavigationDelegate {
        weak var box: UIView?
        var front: WKWebView?
        var back: WKWebView?
        var inline = false
        var onHeight: (@MainActor (CGFloat) -> Void)?
        private var shown: String?
        private var pending: String?
        private var heights: [ObjectIdentifier: CGFloat] = [:]

        /// Only the visible page sizes the message; the one loading behind it waits its turn.
        func measured(_ web: WKWebView?, _ h: CGFloat) {
            guard let web else { return }
            heights[ObjectIdentifier(web)] = h
            if web === front { onHeight?(h) }
        }

        func show(_ html: String, path: String) {
            guard html != shown, html != pending, let box else { return }
            pending = html
            back?.removeFromSuperview()
            let web = make()
            web.alpha = front == nil ? 1 : 0
            web.frame = box.bounds
            web.autoresizingMask = [.flexibleWidth, .flexibleHeight]
            box.insertSubview(web, at: 0)
            back = web
            web.loadHTMLString(Artifacts.document(html, path: path, inline: inline), baseURL: Artifacts.baseURL(path))
        }

        private func make() -> WKWebView {
            let config = WKWebViewConfiguration()
            config.websiteDataStore = Artifacts.store
            config.allowsInlineMediaPlayback = true
            if inline {
                config.userContentController.add(WeakHandler(self), name: "height")
                config.userContentController.addUserScript(WKUserScript(source: Artifacts.measure, injectionTime: .atDocumentEnd, forMainFrameOnly: true))
            }
            let web = WKWebView(frame: .zero, configuration: config)
            web.isOpaque = false
            web.backgroundColor = .clear
            web.scrollView.backgroundColor = .clear
            web.scrollView.isScrollEnabled = !inline
            web.scrollView.bounces = false
            web.scrollView.contentInsetAdjustmentBehavior = .never
            web.navigationDelegate = self
            return web
        }

        func webView(_ web: WKWebView, didFinish navigation: WKNavigation!) {
            guard web === back else { return }
            // One more frame so the page has painted before it becomes the visible one.
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.05) { [weak self] in
                guard let self, web === self.back else { return }
                let old = self.front
                web.alpha = 1
                self.box?.bringSubviewToFront(web)
                old?.removeFromSuperview()
                old?.configuration.userContentController.removeAllScriptMessageHandlers()
                if let old { self.heights[ObjectIdentifier(old)] = nil }
                self.front = web
                if let h = self.heights[ObjectIdentifier(web)] { self.onHeight?(h) }
                self.back = nil
                self.shown = self.pending
                self.pending = nil
            }
        }

        func webView(_ web: WKWebView, didFail navigation: WKNavigation!, withError error: Error) {
            if web === back { pending = nil }
        }

        /// The page stays in its box: the first load runs, links to the web open in Safari, the
        /// rest (laptop paths, other hosts) is refused.
        func webView(_ web: WKWebView, decidePolicyFor action: WKNavigationAction) async -> WKNavigationActionPolicy {
            guard action.navigationType == .linkActivated, let url = action.request.url else { return .allow }
            if url.scheme == "https" || url.scheme == "http", url.host != "artifact.lumo.local" {
                await UIApplication.shared.open(url)
            }
            return .cancel
        }
    }
}

/// A page inside a reply, where the agent named it. Nothing around it says "file": it has no title,
/// no frame and no spinner, fades in once painted, and is exactly as tall as its content.
/// Long-press for full screen or the source.
struct ArtifactEmbed: View {
    @Environment(AppModel.self) private var model
    let path: String
    @State private var source = ArtifactSource()
    @State private var height: CGFloat = 0

    var body: some View {
        ZStack {
            if let html = source.text {
                ArtifactWeb(html: html, path: path, inline: true) { h in
                    let fit = min(max(h, 24), 900)
                    if abs(fit - height) > 1 { withAnimation(.smooth(duration: 0.25)) { height = fit } }
                }
            }
        }
        .frame(maxWidth: .infinity)
        .frame(height: height)
        .opacity(height > 0 ? 1 : 0)
        .padding(.vertical, height > 0 ? 4 : 0)
        .contextMenu {
            Button("Open full screen", systemImage: "arrow.up.left.and.arrow.down.right") { model.opening = Opening(path: path) }
        }
        .task(id: path) { await source.watch(path, with: model.lumo) }
    }
}

/// Full screen: the page, or its source.
struct ArtifactFullView: View {
    @Environment(AppModel.self) private var model
    let path: String
    let initial: String
    @State private var source = ArtifactSource()
    @State private var showSource = false

    var body: some View {
        let html = source.text ?? initial
        Group {
            if showSource {
                CodeLines(text: html, truncated: false)
            } else {
                ArtifactWeb(html: html, path: path).ignoresSafeArea(edges: .bottom)
            }
        }
        .toolbar {
            ToolbarItem(placement: .principal) {
                Picker("View", selection: $showSource) {
                    Text("Page").tag(false)
                    Text("Source").tag(true)
                }
                .pickerStyle(.segmented).frame(width: 180)
            }
        }
        .task(id: path) { await source.watch(path, with: model.lumo) }
    }
}
