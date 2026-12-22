# Accessibility audit

This audit covers the editor, explorer, command palette, terminal, Git
workbench, AI chat, settings, and supporting panels in Nova 1.0. It records
what is implemented, what is covered by automated tests, and what must be
manually checked with platform assistive technology before a release is
tagged.

## Summary

| Area | Status |
| --- | --- |
| Keyboard navigation and shortcuts | Implemented across primary surfaces; see matrix below |
| Visible focus rings | Implemented for standard egui widgets and custom controls |
| Screen-reader roles and labels | Custom controls publish AccessKit roles/labels; a polite live region announces status events |
| High-contrast theme | Implemented (`High contrast`) |
| Color-blind-safe diagnostics | Implemented (deuteranopia, protanopia, tritanopia modes) |
| Font/UI scaling | Implemented (75% to 200% whole-interface UI scale) |
| Reduced motion | Implemented (master toggle plus animation checkboxes) |
| Localization | Partial: built-in catalogs for English, Spanish, French, German, Portuguese (Brazil), and Arabic cover the Settings shell/sections, LSP document-feature controls, accessibility/release controls, and selected command labels; user overlay support; remaining chrome/dialogs fall back to English |
| RTL layout | Partial: RTL locale detection plus main shell chrome and Settings navigation mirroring; code, terminal output, extension webviews/preview, custom list rows, most standalone dialogs, the installer/uninstaller, and newer extension/index-status/language-status panels remain LTR; no bidi text shaping (audit below) |
| Platform screen-reader verification | Manual release checklist item; verify with Windows Narrator or NVDA |

## Keyboard navigation and focus

- Focusable standard controls use egui's layout-order Tab traversal, including
  dialogs, settings, lists, and text inputs.
- Focused widgets and custom controls draw a 2 px accent focus ring; standard
  egui widgets use an accent `active`/`open` stroke defined in
  `apply_palette_visuals`.
- Modal surfaces consume Escape or cancel actions and restore editor focus
  where applicable. Command palette, settings, dialogs, and terminal search
  explicitly return focus to the editor or input after dismissal.
- `F6` moves keyboard focus between the explorer tree and the editor when no
  modal surface is open. Explorer rows are focusable clickable controls that
  egui activates with Space/Enter (and via AccessKit click actions), expose
  button roles, and draw a focus ring.

### Surface matrix

| Surface | Keyboard support | Screen-reader support |
| --- | --- | --- |
| Editor | Full text editing, selection, undo/redo, command shortcuts, goto line, multi-cursor and Vim mode behavior | Editor text area is a standard egui text edit; status changes are announced through the live region |
| Explorer | Focus via `F6`; rows/roots are focusable buttons with visible focus rings, activated with Space/Enter; Tab moves through focusable rows and controls; files and folders can also be reached through the command palette and file picker | Rows expose `Button` role with `File <name>`, `Folder <name>`, or `Workspace folder <name>` labels |
| Command palette | `Ctrl+Shift+P` focuses search, arrow keys change selection, Enter runs, Escape closes | Search input and result list are standard focusable widgets |
| Terminal | Full keyboard input including printable keys, navigation, function keys, `Tab` completion, `Ctrl+C`/`Ctrl+V`, search focus and Escape handling; tab strip controls are focusable buttons | Terminal tab and close controls expose labels; live region announces command completion, session exit, and bell |
| Git workbench | Modal escape/close handling, focusable form controls/buttons, keyboard-activatable confirmation and commit/push actions | Buttons and inputs use standard roles; Git push confirmation is a focus-managed modal |
| AI chat | Focusable message input, `Ctrl+Enter` send, Escape/cancel behavior, provider/model selectors with ComboBox roles and labels | Chat controls publish button/ComboBox roles; response completion and errors are announced |
| Settings | Section navigation and controls are standard focusable widgets; search field is focusable; Escape closes | Standard labels and controls; section headings are rendered as text labels |
| Diagnostics/status | Status bar diagnostics button and status items expose button roles and descriptive tooltips/labels | Diagnostic count changes are announced (`Diagnostics: N errors, ...`) |
| Tasks | Task center and run controls are standard focusable widgets | Task completion/failure status is announced through the live region |

## Screen-reader roles and announcements

Custom-painted controls explicitly publish AccessKit `WidgetInfo` with an
appropriate role and label, for example:

- Top-bar action buttons and activity-bar buttons: `Button` with the visible
  label or tooltip.
- Editor tabs and close buttons: selected `Button` with tab title and
  `Close <title>`.
- Explorer rows: `Button` with file/folder/workspace labels.
- Terminal tabs, close buttons, and toolbar actions: `Button` with labels.
- AI chat controls: `Button` and `ComboBox` with labels.
- Status/diagnostic controls: `Button` with counts and tooltip descriptions.

A hidden status element with `Role::Status` and `Live::Polite` is updated by
`EditorApp::announce`. Announced events include:

- Diagnostic summary changes in the status bar.
- Terminal command completion, session exit, and terminal bell events.
- Task completion or failure status.
- AI response ready, empty/oversized response rejection, and request failure.
- Diagnostics copy/export results and update check/install status.

## Contrast, color, and scaling

- Themes: `Dark`, `Light`, and `High contrast`. High contrast uses a pure
  black background, white foreground text, a strong border, and thicker window
  strokes, and keeps the accent focus ring.
- Diagnostic colors: standard plus deuteranopia, protanopia, and tritanopia
  safe palettes adjust error/warning diagnostic colors for both dark-like and
  light themes.
- UI scaling: a 0.75 to 2.0 whole-interface scale (`UiConfig.ui_scale`) with
  sanitized bounds on load. Editor font size remains independently
  configurable in Typography settings.
- Reduced motion: disables smooth scrolling, smooth cursor motion, and cursor
  blinking; the individual smooth-scroll, smooth-caret, and cursor-blink
  controls are disabled while reduced motion is on.
- Focus indication and selection remain visible in all themes.

## Localization and RTL audit

- Built-in catalogs ship for `en`, `es`, `fr`, `de`, `pt-BR`, and `ar`.
- Built-in catalog coverage currently includes the Settings shell (sections,
  subtitles, and search labels), language-server document-feature controls,
  accessibility/release controls, and selected command labels; remaining UI
  strings (including newer extension/marketplace, index-status,
  language-status, and installer/uninstaller surfaces) fall back to English or
  user locale overlays. This is an explicitly partial coverage scope, not full
  UI localization.
- Catalogs can be extended or overridden per data directory with JSON files
  under `<data_dir>/locales/<locale>.json` (key -> translated string). Built-in
  strings remain the fallback for missing keys, and English is the final
  fallback.
- Locale normalization maps language variants (for example `ES_mx` to `es`,
  `pt` to `pt-BR`) and unknown locales to English.
- Right-to-left locales are detected for Arabic, Hebrew, Persian, Urdu,
  Pashto, Yiddish, Divehi, Kurdish, and Sorani. The interface shows an RTL
  indicator in Settings and exposes `i18n::text_direction()` (`ltr`/`rtl`).
- RTL audit result (partial 1.0 mirroring): when `i18n::is_rtl()` is true, the
  main shell mirrors its layout using direction-aware helpers in
  `src/app/ui_helpers.rs`. The native menu bar, custom title-bar controls and
  title, top-bar tabs and toolbar, activity bar (moved to the right), Explorer
  (configured side inverted), Outline/AI/Debug side panels (moved to the left),
  and status bar flow right-to-left. Tabs mirror their internal close button,
  group marker, active underline, and text clipping; activity/status/mode/nav
  buttons, custom toggles, and title-bar hit targets mirror their internal
  icon/text placement. The Settings window mirrors its root layout, navigation
  rail placement, search/import/export toolbar, section controls, and footer
  buttons.
- RTL limitations: the code editor, integrated terminal output, Markdown
  preview, custom-painted Explorer tree rows, most standalone dialogs, the
  standalone installer/uninstaller window, and the newer extension/marketplace
  and index/language-status windows keep left-to-right internals.
  epaint/egui 0.38 does not shape bidirectional text, so mixed-direction strings
  may not render in strict bidi reading order. The Settings note states this
  scope explicitly.

## Automated coverage

The test suite includes checks for:

- Locale normalization, RTL locale detection, `text_direction()`, catalog
  loading, user overlay JSON loading and fallback, localized Settings/LSP/
  command strings, and catalog key parity across all built-in locales
  (duplicate keys, empty values, and missing/extra keys versus English are
  rejected by tests).
- RTL shell layout helpers (`rtl_locale_mirrors_shell_layout_helpers`) verify
  direction-aware start/end/horizontal layouts and mirrored horizontal flow
  under the Arabic locale; `rtl_shell_and_settings_render_in_arabic_locale`
  renders a full shell/Settings frame under Arabic.
- High-contrast palette values and theme selection.
- Reduced-motion defaults and behavior (smooth scroll/caret disabling).
- Settings sanitization for `ui_scale` (clamped) and `locale` (blank
  fallback).
- Terminal search focus/Escape behavior and keyboard input mapping.
- Command palette keyboard handling (Enter, Escape, arrow navigation).

## Manual release checklist (screen reader and keyboard)

Run on Windows with the release installer build:

1. Enable Windows Narrator or NVDA and start Nova. Confirm the window title,
   top-bar controls, tabs, and status bar are announced with meaningful names.
2. Tab through the top bar, activity bar, editor tabs, explorer, terminal, AI
   chat, and Settings. Confirm focus is always visible and the order follows
   the visual layout.
3. Use `F6` to move focus to the explorer, Tab through rows, activate a
   file or folder with Space/Enter (or an assistive-technology click action),
   and return focus to the editor.
4. Open the command palette with `Ctrl+Shift+P`, navigate results with the
   arrow keys, run a command with Enter, and dismiss with Escape.
5. Trigger a diagnostic count change, a terminal command completion, a task
   completion, and an AI response. Confirm each is announced without
   interrupting typing.
6. Switch to `High contrast` and each color-blind diagnostic palette; verify
   text, selection, focus rings, and error/warning indicators remain
   distinguishable.
7. Set UI scale to 200% and 75%; confirm controls remain reachable and no
   critical dialog is clipped.
8. Enable `Reduce motion`; confirm smooth scrolling, cursor motion, and cursor
   blinking stop and the related controls are disabled.
9. Switch to each built-in locale, including Arabic, and verify labels render
   without missing-key placeholders. Under Arabic, confirm the Settings note
   describes partial RTL mirroring, the activity bar moves to the right, the
   Explorer and side panels invert sides, top-bar tabs/toolbar and the status
   bar flow right-to-left, Settings navigation and its buttons mirror, and the
   editor, terminal, and extension webviews/preview remain left-to-right. Record any
   bidirectional text-order issues caused by egui's lack of bidi shaping.
10. Record the Windows version, assistive technology version, and any issues
    in the release checklist.
