import SwiftUI

/// The chrome primitives, ported from the ChatGPT iOS UI recreation (Design.swift) and
/// themed with Lumo's Slack palette. Control layer only — chrome, never content.

/// A rounded-corner card: the section container behind grouped controls.
struct GroupCard<Content: View>: View {
    var outlined = false
    @ViewBuilder var content: Content
    var body: some View {
        VStack(spacing: 0) { content }
            .padding(.vertical, 10)
            .background(Slack.raised, in: RoundedRectangle(cornerRadius: 26))
            .overlay {
                if outlined {
                    RoundedRectangle(cornerRadius: 26).stroke(Slack.outline, lineWidth: 1)
                }
            }
    }
}

/// A settings-style row: 20pt icon in a colored slot, 17pt title, optional trailing
/// detail text / status dot / chevron.
struct SettingsRow: View {
    let title: String
    var icon: String? = nil
    var iconColor: Color = .primary
    var detail: String? = nil
    var detailDot: Color? = nil
    var chevron = true
    var rowHeight: CGFloat = 52

    var body: some View {
        HStack(spacing: 14) {
            if let icon {
                Image(systemName: icon).font(.system(size: 20)).foregroundStyle(iconColor).frame(width: 23)
            }
            Text(title).foregroundStyle(Slack.strong)
            Spacer(minLength: 8)
            HStack(spacing: 5) {
                if let detailDot {
                    Circle().fill(detailDot).frame(width: 12, height: 12).accessibilityHidden(true)
                }
                if let detail {
                    Text(detail).foregroundStyle(Slack.muted).lineLimit(1).minimumScaleFactor(0.7)
                }
                if chevron {
                    Image(systemName: "chevron.right").font(.system(size: 13, weight: .semibold))
                        .foregroundStyle(Slack.muted).accessibilityHidden(true)
                }
            }
        }
        .font(.system(size: 17)).padding(.horizontal, 18).frame(minHeight: rowHeight).contentShape(.rect)
    }
}

/// A hairline divider inset to the row's text column: the row separator inside a GroupCard.
struct RowDivider: View {
    var leading: CGFloat = 52
    var body: some View { Divider().overlay(Slack.line).padding(.leading, leading).padding(.trailing, 16) }
}

/// A section heading above a GroupCard: semibold secondary title, 16pt leading inset.
struct SectionTitle: View {
    let title: String
    var body: some View {
        Text(title).font(.system(size: 17, weight: .semibold)).foregroundStyle(Slack.muted)
            .padding(.leading, 16).padding(.bottom, -17)
    }
}
