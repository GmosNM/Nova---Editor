# Markdown Preview

First-party Nova extension that renders Markdown previews in a webview panel
running through Nova's JavaScript extension host.

Commands:

- `Markdown: Open Preview` (`nova.markdown.openPreview`)
- `Markdown: Open Preview to the Side` (`nova.markdown.openPreviewToSide`)
- `Markdown: Toggle Preview` (`nova.markdown.togglePreview`, `Ctrl+Shift+V` in Markdown editors)
- `Markdown: Refresh Preview` (`nova.markdown.refreshPreview`)

The extension converts Markdown to a safe HTML subset itself and hands the HTML
to the webview panel; Nova renders that subset with its native egui renderer
without executing scripts or loading remote resources.
