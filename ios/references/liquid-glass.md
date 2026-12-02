# Liquid Glass — the rules this app follows

Source of truth for anything wearing Apple's Liquid Glass in the iPhone app. Read this before
touching the bottom bar, toolbar items, floating buttons, sheets or any other chrome. It is a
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
  sane clamp (see `BottomTabBar.height(for:)`).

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

### Glass and safe areas (the bar case)

This is where the app got it wrong once, so it is a rule now:

- Glass floats **over** scrolling content. Content passes behind it, gets blurred, and the bar
  reads as glass. That is the whole effect.
- **Don't** host a glass bar in `.safeAreaInset(edge: .bottom)`. `safeAreaInset` insets the modified
  view by the bar's height ("The modified view is inset by the height of `content`, from `edge`,
  with its safe area increased by the same amount", [safeAreaInset](https://developer.apple.com/documentation/SwiftUI/View/safeAreaInset(edge:alignment:spacing:content:))),
  so the bar sits in a strip where no content can render. A glass bar there has only the flat app
  background to sample: it looks like a solid slab.
- **Do** draw the bar as `.overlay(alignment: .bottom)` and make room with content margins
  (`.contentMargins(.bottom, …, for: .scrollContent)` on the scroll view, or `safeAreaPadding` for a
  container). Rows then still scroll *under* the glass, and at rest the last row sits above it.
- **Do** keep the bar clear of the home indicator: it sits above the bottom safe area with a small
  gap, and the room reserved for it includes that gap (`BottomTabBar.room(scale:)`).
- **Do** hide the bar for the keyboard and collapse its reserved room at the same time; otherwise
  the content keeps a dead 70pt strip above the keyboard. State: `AppModel.typing`.
- System bars get a scroll edge effect for free — "a subtle blur and fade effect applied to content
  under system toolbars" (WWDC25 · 323). Tune it with
  [`scrollEdgeEffectStyle(_:for:)`](https://developer.apple.com/documentation/SwiftUI/View/scrollEdgeEffectStyle(_:for:))
  rather than adding your own fade layer.

### Accessibility

- **Reduce Transparency** (Settings → Accessibility → Display & Text Size): the system flattens
  glass. Honour it — never fake translucency. This app draws the same capsule as an opaque
  `Slack.raised` plane with a light rim and a shadow (`BarSurface`), so it still reads as chrome
  above the content. It will not look like glass while that setting is on, and that is correct.
  See [`accessibilityReduceTransparency`](https://developer.apple.com/documentation/SwiftUI/EnvironmentValues/accessibilityReduceTransparency).
- **Increase Contrast** makes system materials more opaque and outlines stronger; use semantic
  colours (this app's `Slack.*`) so it follows, and keep at least one visible edge.
- **Reduce Motion**: skip morphs/springs for glass transitions; keep state changes instant.
- **Legibility**: foreground on glass is vibrant by design; use the tinted/strong foreground for
  selected items and muted for the rest, and never a low-contrast grey label on glass. Test the bar
  over a light photo, a dark chat and a bright document.
- **VoiceOver**: the glass is decoration. Every control in it needs its own label, and a selected
  tab needs `.isSelected`. Custom bars are not announced as a tab bar unless you add the trait —
  say "Home, tab, 1 of 4" style hints if a future bar needs it.
- **Dark/light**: glass adapts; never hardcode white/black text on it.

## The app's own bar, as the worked example

`BottomTabBar` (`LumoPhone/Sources/LumoPhone/LumoPhoneApp.swift`) is the reference implementation:

- width: `0.80 × proxy.size.width` from a `GeometryReader`, centred;
- height: `min(max(width × 0.19, 52), 64) × textScale` — width-proportional, clamped, grown by
  Dynamic Type (`@ScaledMetric(relativeTo: .caption2)`);
- surface: `GlassEffectContainer { … .glassEffect(.regular.interactive(), in: .capsule) }`, with the
  reduce-transparency plane as the fallback;
- placement: `View.bottomBar()` → `contentMargins(.bottom, room)` + `.overlay(alignment: .bottom)`,
  applied to a tab root *inside* its `NavigationStack` so a pushed screen covers the bar exactly
  like the system bar. Dash places it itself, under its own filter bar;
- keyboard: `AppModel.typing` collapses both the bar and the reserved room.

If a future iOS changes the system tab bar again, this bar is independent of it: the only
assumptions are `.toolbar(.hidden, for: .tabBar)` still hides the native bar and
`.overlay` still draws above scroll content. Fix those, not the capsule.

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
