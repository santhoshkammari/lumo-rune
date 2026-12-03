import SwiftUI
import UIKit

/// Holding the middle of the bottom bar is the same as tapping Home's voice button: it starts the
/// recording and the usual top bar shows. The press sits on the real tab bar, so a quick tap
/// still switches tabs.
struct TabBarVoiceHold: UIViewRepresentable {
    let model: AppModel

    func makeUIView(context: Context) -> HookView { HookView(model: model) }
    func updateUIView(_ view: HookView, context: Context) { view.model = model; view.attach() }

    final class HookView: UIView, UIGestureRecognizerDelegate {
        var model: AppModel
        private weak var bar: UITabBar?
        private var keptTab = "home"
        private var keptIndex = 0

        init(model: AppModel) {
            self.model = model
            super.init(frame: .zero)
            isUserInteractionEnabled = false
        }

        required init?(coder: NSCoder) { fatalError("init(coder:) is not used") }

        override func didMoveToWindow() {
            super.didMoveToWindow()
            attach(tries: 12)
        }

        func attach(tries: Int = 0) {
            guard bar == nil else { return }
            if let found = window?.rootViewController.flatMap({ Self.tabBar(in: $0.view) }) {
                let press = UILongPressGestureRecognizer(target: self, action: #selector(held(_:)))
                press.minimumPressDuration = 0.35
                press.delegate = self
                found.addGestureRecognizer(press)
                bar = found
            } else if tries > 0 {
                DispatchQueue.main.asyncAfter(deadline: .now() + 0.25) { [weak self] in self?.attach(tries: tries - 1) }
            }
        }

        private static func tabBar(in view: UIView) -> UITabBar? {
            if let bar = view as? UITabBar { return bar }
            for sub in view.subviews { if let bar = tabBar(in: sub) { return bar } }
            return nil
        }

        override func gestureRecognizerShouldBegin(_ g: UIGestureRecognizer) -> Bool {
            guard let bar, !bar.isHidden, bar.alpha > 0.1 else { return false }
            return abs(g.location(in: bar).x - bar.bounds.midX) < bar.bounds.width * 0.16
        }

        func gestureRecognizer(_ g: UIGestureRecognizer, shouldRecognizeSimultaneouslyWith other: UIGestureRecognizer) -> Bool { true }

        private static func controller(for bar: UITabBar, in vc: UIViewController?) -> UITabBarController? {
            guard let vc else { return nil }
            if let tbc = vc as? UITabBarController, tbc.tabBar === bar { return tbc }
            for child in vc.children { if let tbc = controller(for: bar, in: child) { return tbc } }
            return controller(for: bar, in: vc.presentedViewController)
        }

        /// The release lands on the bar and would select the middle tab: put the screen you were on back.
        private func restore() {
            if model.tab != keptTab { model.tab = keptTab }
            if let bar, let tbc = Self.controller(for: bar, in: window?.rootViewController), tbc.selectedIndex != keptIndex {
                tbc.selectedIndex = keptIndex
            }
        }

        @objc private func held(_ g: UILongPressGestureRecognizer) {
            switch g.state {
            case .began:
                keptTab = model.tab
                keptIndex = bar.flatMap { Self.controller(for: $0, in: window?.rootViewController) }?.selectedIndex ?? 0
                model.holdingBar = true
                Task { await model.voiceTap() }
            case .ended, .cancelled, .failed:
                for delay in [0.0, 0.1, 0.3] {
                    DispatchQueue.main.asyncAfter(deadline: .now() + delay) { [weak self] in self?.restore() }
                }
                DispatchQueue.main.asyncAfter(deadline: .now() + 0.5) { [model] in model.holdingBar = false }
            default:
                break
            }
        }
    }
}
