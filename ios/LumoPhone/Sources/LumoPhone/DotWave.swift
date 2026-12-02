import SwiftUI

/// The dictation waves, after Hex's dot scope: a grid of dots where two mirrored strands braid
/// across, swelling with your voice. Starting breathes dim, recording follows the loudness
/// history (newest on the right), finishing runs a light along the strands.
struct DotWave: View {
    let history: [Float]
    let phase: Dictation.Phase
    var color: Color = .primary
    var rows = 9

    var body: some View {
        TimelineView(.animation) { timeline in
            Canvas { ctx, size in
                draw(&ctx, size, t: timeline.date.timeIntervalSinceReferenceDate)
            }
        }
        .accessibilityLabel(phase == .recording ? "Recording" : "Getting ready")
    }

    private func draw(_ ctx: inout GraphicsContext, _ size: CGSize, t: Double) {
        let cols = history.count
        guard cols > 1, rows > 1 else { return }
        let pitchX = size.width / CGFloat(cols)
        let pitchY = size.height / CGFloat(rows)
        let radius = min(pitchX, pitchY) * 0.34
        let mid = Double(rows - 1) / 2
        let breath = 0.5 + 0.5 * sin(t * 2 * .pi / 2.4)
        let head = (t * 34).truncatingRemainder(dividingBy: Double(cols + 16)) - 8

        for c in 0..<cols {
            let level = Double(history[c])
            let x = Double(c)
            // Ends fade out, so the waves sit in the bar without hard edges.
            let edge = min(1, min(x + 1, Double(cols) - x) / 5)
            let amp: Double
            var glow = 0.0
            switch phase {
            case .recording:
                amp = 0.55 + level * (mid - 0.45)
            case .finishing:
                amp = 0.9
                glow = exp(-pow(x - head, 2) / 10)
            default:
                amp = 0.35 + 0.3 * breath
            }
            let wave = sin(t * 3.4 + x * 0.36)
            let a = mid + amp * wave
            let b = mid - amp * wave
            let dim = phase == .recording || phase == .finishing ? 1.0 : 0.55
            for r in 0..<rows {
                let y = Double(r)
                let d = min(abs(y - a), abs(y - b))
                var light = exp(-d * d / 0.45)
                if y > min(a, b) && y < max(a, b) { light = max(light, 0.16 + 0.3 * level) }
                light = min(1, light + glow * 0.8)
                let alpha = (0.10 + 0.85 * light * dim) * edge
                let center = CGPoint(x: (CGFloat(c) + 0.5) * pitchX, y: (CGFloat(r) + 0.5) * pitchY)
                let rr = radius * (0.75 + 0.35 * light)
                ctx.fill(Path(ellipseIn: CGRect(x: center.x - rr, y: center.y - rr, width: rr * 2, height: rr * 2)),
                         with: .color(color.opacity(alpha)))
            }
        }
    }
}
