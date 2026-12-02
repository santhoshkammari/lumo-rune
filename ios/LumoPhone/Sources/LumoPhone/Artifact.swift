import SwiftUI
import UIKit
import WebKit

/// Generated UI in chat: an agent writes a self-contained `.html` (or `.svg`) file on the laptop and
/// names its path in a reply; the reply shows it live, interactive, right under the text. When the
/// agent edits the file, the new version loads off screen and swaps in on one frame, so the card
/// never blanks or flashes.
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

    /// One origin for every page, so `localStorage` (a chess position, slider values) survives a swap.
    static func baseURL(_ path: String) -> URL? {
        URL(string: "https://artifact.lumo.local/")?.appendingPathComponent((path as NSString).lastPathComponent)
    }

    /// The document to load: SVG is wrapped so it scales to the card.
    static func document(_ text: String, path: String) -> String {
        guard (path as NSString).pathExtension.lowercased() == "svg" else { return text }
        return """
        <!doctype html><meta name="viewport" content="width=device-width,initial-scale=1">
        <style>html,body{margin:0;height:100%;display:grid;place-items:center;background:transparent}svg{max-width:100%;max-height:100%;height:auto}</style>
        \(text)
        """
    }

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
    var scrolls = true

    func makeCoordinator() -> Coordinator { Coordinator() }

    func makeUIView(context: Context) -> UIView {
        let box = UIView()
        box.backgroundColor = .clear
        box.clipsToBounds = true
        context.coordinator.box = box
        context.coordinator.scrolls = scrolls
        context.coordinator.show(html, path: path)
        return box
    }

    func updateUIView(_ box: UIView, context: Context) {
        context.coordinator.scrolls = scrolls
        context.coordinator.show(html, path: path)
    }

    static func dismantleUIView(_ box: UIView, coordinator: Coordinator) {
        coordinator.front?.stopLoading()
        coordinator.back?.stopLoading()
    }

    @MainActor final class Coordinator: NSObject, WKNavigationDelegate {
        weak var box: UIView?
        var front: WKWebView?
        var back: WKWebView?
        var scrolls = true
        private var shown: String?
        private var pending: String?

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
            web.loadHTMLString(Artifacts.document(html, path: path), baseURL: Artifacts.baseURL(path))
        }

        private func make() -> WKWebView {
            let config = WKWebViewConfiguration()
            config.websiteDataStore = Artifacts.store
            config.allowsInlineMediaPlayback = true
            let web = WKWebView(frame: .zero, configuration: config)
            web.isOpaque = false
            web.backgroundColor = .clear
            web.scrollView.backgroundColor = .clear
            web.scrollView.isScrollEnabled = scrolls
            web.scrollView.bounces = false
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
                self.front = web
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

/// The card under a reply: title bar with the file name and an expand button, the live page below.
struct ArtifactCard: View {
    @Environment(AppModel.self) private var model
    let path: String
    @State private var source = ArtifactSource()

    var body: some View {
        VStack(spacing: 0) {
            HStack(spacing: 8) {
                Image(systemName: "sparkles.rectangle.stack").foregroundStyle(Slack.muted)
                Text((path as NSString).lastPathComponent).font(.footnote.weight(.semibold))
                    .foregroundStyle(Slack.strong).lineLimit(1)
                Spacer()
                Button { model.opening = Opening(path: path) } label: {
                    Image(systemName: "arrow.up.left.and.arrow.down.right")
                }
                .buttonStyle(.plain).foregroundStyle(Slack.muted)
                .accessibilityLabel("Open full screen")
            }
            .padding(.horizontal, 12).padding(.vertical, 8)
            Divider().overlay(Slack.line)
            ZStack {
                if let html = source.text {
                    ArtifactWeb(html: html, path: path)
                } else if let error = source.error {
                    Label(error, systemImage: "exclamationmark.triangle").font(.footnote).foregroundStyle(Slack.muted)
                } else {
                    ProgressView()
                }
            }
            .frame(height: 380)
        }
        .background(Slack.raised, in: .rect(cornerRadius: 14, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: 14, style: .continuous).strokeBorder(Slack.line))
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
