# Liquid Glass — the rules this app follows

Source of truth for anything wearing Apple's Liquid Glass in the iPhone app. Read this before
touching the system tab bar, toolbar items, floating buttons, sheets or any other chrome. It is a
summary of Apple's own material, quoted and linked; when this file and a guess disagree, this file
and Apple win.

**Requirement:** iOS 26 SDK. `glassEffect`, `GlassEffectContainer`, `.buttonStyle(.glass)` and
`.buttonStyle(.glassProminent)` are iOS 26.0 APIs — `ios/LumoPhone/Package.swift` targets
`.iOS("26.1")`, so they are available everywhere in this package. Nothing here has a fallback for
iOS 18/19; do not add one.

## What Liquid Glass is

> "Liquid Glass forms a distinct functional layer for controls and navigation elements — like tab
> bars and sidebars — that floats above the content layer, establishing a clear visual hierarchy
> between functional elements and content. Liquid Glass allows content to scroll and peek through
> from beneath these elements to give the interface a sense of dynamism and depth, all while
> maintaining legibility for controls and navigation."
> — [HIG · Materials](https://developer.apple.com/design/human-interface-guidelines/materials)

> "Liquid Glass is a material that blurs content behind it, reflects color and light of surrounding
> content, and reacts to touch and pointer interactions in real time."
> — [Applying Liquid Glass to custom views](https://developer.apple.com/documentation/SwiftUI/Applying-Liquid-Glass-to-custom-views)

Both sentences describe the same requirement: **there must be content behind the glass.** Glass
over an empty, flat strip is a grey slab with a rim — it samples nothing, so nothing happens.

## Do / don't

### What gets glass

- **Do** put it on the control and navigation layer: tab bars, bottom/floating bars, toolbars,
  floating action buttons, filter pills, search capsules, composer controls, badges that are
  controls.
- **Do** prefer the system components, which already have it: `TabView`, `NavigationStack` toolbars,
  `.buttonStyle(.glass)`, `.buttonStyle(.glassProminent)`, sheets.
- **Do** use `.glassProminent` (or a tint) only for the one action that matters on the screen —
  "For especially important views, use a tint modifier. Similar to toolbar buttons, only use this
  to convey meaning." ([WWDC25 · Build a SwiftUI app with the new design](https://developer.apple.com/videos/play/wwdc2025/323/))
- **Do** keep it rare: "Use Liquid Glass effects sparingly... Limit these effects to the most
  important functional elements in your app." (HIG · Materials)

### What must never get glass

- **Don't** use it in the content layer. "Don't use Liquid Glass in the content layer... Instead,
  use standard materials for elements in the content layer, such as app backgrounds." (HIG ·
  Materials) That means: list rows, message bubbles, cards/tiles, section headers, text, images,
  avatars, task rows, diff lines, PR rows, anything whose job is to be read.
- **Don't** wrap a whole screen in it, and don't put it behind text you have to read over busy
  imagery. If a content-layer surface needs separation, use `.regularMaterial` / `.thinMaterial`
  (standard materials), which are the content-layer tool.
- **Don't** stack glass on glass: "glass can not sample other glass, so having nearby glass elements
  in different containers will result in inconsistent behavior." (WWDC25 · 323)
- **Don't** put an opaque or darkening plate behind bar items: "If your app has any extra
  backgrounds or darkening effects behind the bar items, make sure to remove them, as these will
  interfere with the effect." (WWDC25 · 323) A flat fill under a glass capsule cancels it.

### Variants

- `.regular` — the default and what this app uses. "The regular variant blurs and adjusts the
  luminosity of background content to maintain legibility of text and other foreground elements...
  Use the regular variant when background content might create legibility issues, or when components
  have a significant amount of text." (HIG · Materials)
- `.clear` — "highly translucent... Use this variant for components that float above media
  backgrounds — such as photos and videos." Add a dark dimming layer (~35%) when the content behind
  is bright, or the controls become illegible. (HIG · Materials, [Glass.clear](https://developer.apple.com/documentation/SwiftUI/Glass/clear))
  This app does not currently need `.clear`; don't reach for it for "more glass".

### Shape and sizing

- Use a **capsule** for compact bar/control shapes (`in: .capsule`) and a **rounded rectangle** for
  larger surfaces — "use a rounded rectangle if you're applying the effect to larger components
  that would look odd as a Capsule." (Applying Liquid Glass to custom views)
- Size from the layout, not from numbers copied off a screenshot: widths/heights come from the
  screen or the bar's own width, and Dynamic Type scales what holds text. Never hardcode a pt width
  for a bar.
- Keep floating chrome proportional: a bar's height should follow its width and its text, within a
  sane clamp.

### Composing it

- **Do** apply `.glassEffect(_:in:)` **after** the modifiers that shape the view: "Apply the
  `glassEffect(_:in:)` modifier after other modifiers that affect the appearance of the view."
- **Do** put a set of glass shapes in one `GlassEffectContainer`: "Use GlassEffectContainer when
  applying Liquid Glass effects on multiple views to achieve the best rendering performance... A
  container also allows views with Liquid Glass effects to blend their shapes together and to morph."
  ([GlassEffectContainer](https://developer.apple.com/documentation/SwiftUI/GlassEffectContainer))
- **Do** add `.interactive()` to glass that is tappable — it "make[s] them react to touch and
  pointer interactions", the same response system buttons have.
- **Do** use `glassEffectID(_:in:)` + `@Namespace` when shapes appear/disappear and should morph.
- **Don't** create a container per control; "Creating too many Liquid Glass effect containers and
  applying too many effects to views outside of containers can degrade performance."

### Glass and safe areas (the system tab bar case)

- Glass floats **over** scrolling content. Content passes behind it, gets blurred, and the bar
  reads as glass. That is the whole effect — it is the system's job to draw that for the tab bar,
  not a custom one.
- **Don't** host a glass bar in `.safeAreaInset(edge: .bottom)` or draw one with `.overlay(alignment: .bottom)`
  as a replacement for the system tab bar. The system tab bar is the control/navigation layer:
  it floats over content, reserves its own room and handles Dynamic Type, VoiceOver, keyboard and
  reduce transparency. Hosting a glass bar in a `safeAreaInset` strips content out of the safe area —
  the bar would have only the flat app background to sample: a solid slab.
- System bars get a scroll edge effect for free — "a subtle blur and fade effect applied to content
  under system toolbars" (WWDC25 · 323). Tune it with
  [`scrollEdgeEffectStyle(_:for:)`](https://developer.apple.com/documentation/SwiftUI/View/scrollEdgeEffectStyle(_:for:))
  rather than adding your own fade layer.

### Accessibility

- **Reduce Transparency** (Settings → Accessibility → Display & Text Size): the system flattens
  glass. Honour it — never fake translucency. The system tab bar is flattened by the system, so
  it keeps its shape and separation while that setting is on, and reads as chrome above the content.
  See [`accessibilityReduceTransparency`](https://developer.apple.com/documentation/SwiftUI/EnvironmentValues/accessibilityReduceTransparency).
- **Increase Contrast** makes system materials more opaque and outlines stronger; use semantic
  colours (this app's `Slack.*`) so it follows, and keep at least one visible edge.
- **Reduce Motion**: skip morphs/springs for glass transitions; keep state changes instant.
- **Legibility**: foreground on glass is vibrant by design; use the tinted/strong foreground for
  selected items and muted for the rest, and never a low-contrast grey label on glass. Test the bar
  over a light photo, a dark chat and a bright document.
- **VoiceOver**: the glass is decoration. Every control in it needs its own label, and a selected
  tab needs `.isSelected`. The system tab bar announces itself as a tab bar ("Home, tab, 1 of 3");
  a future custom bar would not.
- **Dark/light**: glass adapts; never hardcode white/black text on it.

## The tab bar is the system bar

The app uses the **system** `TabView` tab bar as the detail column's control layer — one
navigation layer, three tabs (Home, Activity, Dash), system-drawn glass, Dynamic Type, VoiceOver,
keyboard and reduce-transparency handling included. It is built on a system `NavigationSplitView`
root whose leading column is the workspace sidebar (workspaces, repo, Preferences, Help); the sidebar
is the system-managed column, never a custom drawer. The voice action (tap to record, hold and release) is an action, not a screen:
it lives as a toolbar/floating control (`VoiceButton` in the Activity and Dash toolbars, and
inside Home's floating header capsule), never in the tab bar. New chrome work: use the system
bar and put custom glass on toolbars, floating buttons and filter pills — not as a replacement bar.

## Checklist before shipping chrome

1. Is it in the control/navigation layer (a bar, a button, a floating control)? If it is content,
   stop — use standard materials.
2. Is there real content or imagery behind it, or did I just leave it over a flat background?
3. Is every glass shape in one `GlassEffectContainer`, with `.interactive()` where tappable?
4. Does it follow Dynamic Type, VoiceOver, Reduce Transparency, Increase Contrast, dark/light?
5. Did I remove any opaque plate/darkening behind the glass?
6. Build with `ios/scripts/build.sh`; it must end with zero warnings in `Sources/LumoPhone`.

## Official worked example (local)

Apple's own sample — *Landmarks: Building an app with Liquid Glass* — is cloned at
`ios/LandmarksBuildingAnAppWithLiquidGlass/` (323 MB, its own `.git`, **git-ignored, never committed**).
Read it before inventing a structure: `Landmarks/Landmarks/Views/Badges/BadgesView.swift` is the glass
showcase, and the app is built the Apple way — the control layer floats over real content instead of
sitting on a solid plate.

- README: `ios/LandmarksBuildingAnAppWithLiquidGlass/README.md`
- Apple: [Landmarks: Building an app with Liquid Glass](https://developer.apple.com/documentation/swiftui/landmarks-building-an-app-with-liquid-glass)

If the folder is missing, re-clone it at the same path rather than copying snippets into
`Sources/` — the sample is reference, not app code.

## Sources

- [Technology Overview · Liquid Glass](https://developer.apple.com/documentation/TechnologyOverviews/liquid-glass)
- [HIG · Materials](https://developer.apple.com/design/human-interface-guidelines/materials) (Liquid Glass, regular/clear, standard materials)
- [HIG · Accessibility](https://developer.apple.com/design/human-interface-guidelines/accessibility) (Reduce Transparency, Increase Contrast)
- [Applying Liquid Glass to custom views](https://developer.apple.com/documentation/SwiftUI/Applying-Liquid-Glass-to-custom-views)
- [`glassEffect(_:in:)`](https://developer.apple.com/documentation/SwiftUI/View/glassEffect(_:in:)) · [`GlassEffectContainer`](https://developer.apple.com/documentation/SwiftUI/GlassEffectContainer) · [`glassEffectID(_:in:)`](https://developer.apple.com/documentation/SwiftUI/View/glassEffectID(_:in:))
- [`Glass.regular`](https://developer.apple.com/documentation/SwiftUI/Glass/regular) · [`Glass.clear`](https://developer.apple.com/documentation/SwiftUI/Glass/clear)
- [`PrimitiveButtonStyle.glass`](https://developer.apple.com/documentation/SwiftUI/PrimitiveButtonStyle/glass) · [`.glassProminent`](https://developer.apple.com/documentation/SwiftUI/PrimitiveButtonStyle/glassProminent)
- [`scrollEdgeEffectStyle(_:for:)`](https://developer.apple.com/documentation/SwiftUI/View/scrollEdgeEffectStyle(_:for:))
- WWDC25: [Meet Liquid Glass](https://developer.apple.com/videos/play/wwdc2025/219/) · [Build a SwiftUI app with the new design](https://developer.apple.com/videos/play/wwdc2025/323/)
