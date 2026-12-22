const nova = require('@nova/api');

const previews = new Map();

function escapeHtml(value) {
  return String(value == null ? '' : value)
    .replace(/&/g, '&amp;')
    .replace(/</g, '&lt;')
    .replace(/>/g, '&gt;')
    .replace(/"/g, '&quot;')
    .replace(/'/g, '&#39;');
}

function escapeAttr(value) {
  return escapeHtml(value).replace(/\r?\n/g, ' ');
}

function sanitizeUrl(raw) {
  const url = String(raw == null ? '' : raw).trim();
  if (!url) return '';
  if (/^(https?:|mailto:|#)/i.test(url)) return url;
  if (/^[a-z][a-z0-9+.-]*:/i.test(url)) return '';
  return url;
}

function parseLinkAt(text, start) {
  let depth = 0;
  let close = -1;
  for (let index = start; index < text.length; index++) {
    const ch = text[index];
    if (ch === '\\') {
      index++;
      continue;
    }
    if (ch === '[') depth++;
    else if (ch === ']') {
      depth--;
      if (depth === 0) {
        close = index;
        break;
      }
    }
  }
  if (close === -1 || text[close + 1] !== '(') return null;
  let paren = 0;
  let end = -1;
  for (let index = close + 2; index < text.length; index++) {
    const ch = text[index];
    if (ch === '\\') {
      index++;
      continue;
    }
    if (ch === '(') paren++;
    else if (ch === ')') {
      if (paren === 0) {
        end = index;
        break;
      }
      paren--;
    }
  }
  if (end === -1) return null;
  let target = text.slice(close + 2, end).trim();
  const titled = /^(\S+)\s+["'](.*)["']$/.exec(target);
  if (titled) target = titled[1];
  if (target.startsWith('<') && target.endsWith('>')) target = target.slice(1, -1);
  return { label: text.slice(start + 1, close), url: target, end: end + 1 };
}

function findClosing(text, from, marker) {
  let index = from;
  while (index <= text.length - marker.length) {
    const found = text.indexOf(marker, index);
    if (found === -1) return -1;
    if (found === from) {
      index = found + marker.length;
      continue;
    }
    if (text[found - 1] === '\\') {
      index = found + marker.length;
      continue;
    }
    if (marker.length === 1 && text[found + 1] === marker[0]) {
      index = found + 2;
      continue;
    }
    return found;
  }
  return -1;
}

function renderInline(source) {
  const text = String(source == null ? '' : source);
  let out = '';
  let index = 0;
  while (index < text.length) {
    const ch = text[index];
    if (ch === '\\' && index + 1 < text.length && /[\\`*_{}\[\]()#+\-.!|>~]/.test(text[index + 1])) {
      out += escapeHtml(text[index + 1]);
      index += 2;
      continue;
    }
    if (ch === '`') {
      let count = 1;
      while (text[index + count] === '`') count++;
      const fence = '`'.repeat(count);
      const end = text.indexOf(fence, index + count);
      if (end !== -1) {
        let code = text.slice(index + count, end).replace(/\n/g, ' ');
        if (code.startsWith(' ') && code.endsWith(' ') && code.trim()) code = code.slice(1, -1);
        out += `<code>${escapeHtml(code)}</code>`;
        index = end + count;
        continue;
      }
      out += fence;
      index += count;
      continue;
    }
    if (ch === '!' && text[index + 1] === '[') {
      const parsed = parseLinkAt(text, index + 1);
      if (parsed) {
        const url = sanitizeUrl(parsed.url);
        out += `<img alt="${escapeAttr(parsed.label)}"${url ? ` src="${escapeAttr(url)}"` : ''}>`;
        index = parsed.end;
        continue;
      }
    }
    if (ch === '[') {
      const parsed = parseLinkAt(text, index);
      if (parsed) {
        const url = sanitizeUrl(parsed.url);
        const label = renderInline(parsed.label);
        out += url ? `<a href="${escapeAttr(url)}">${label}</a>` : label;
        index = parsed.end;
        continue;
      }
    }
    if (ch === '<') {
      const auto = /^<((?:https?:\/\/|mailto:)[^\s<>]+)>/i.exec(text.slice(index));
      if (auto) {
        const url = sanitizeUrl(auto[1]);
        out += url ? `<a href="${escapeAttr(url)}">${escapeHtml(auto[1])}</a>` : escapeHtml(auto[0]);
        index += auto[0].length;
        continue;
      }
    }
    if (ch === '*' || ch === '_' || ch === '~') {
      const double = text[index + 1] === ch;
      if (ch === '~' && !double) {
        out += escapeHtml(ch);
        index++;
        continue;
      }
      if (ch === '_' && index > 0 && /[A-Za-z0-9]/.test(text[index - 1])) {
        out += escapeHtml(ch);
        index++;
        continue;
      }
      const marker = double ? ch.repeat(2) : ch;
      const end = findClosing(text, index + marker.length, marker);
      if (end !== -1) {
        const inner = renderInline(text.slice(index + marker.length, end));
        if (double) {
          out += ch === '~' ? `<del>${inner}</del>` : `<strong>${inner}</strong>`;
        } else {
          out += `<em>${inner}</em>`;
        }
        index = end + marker.length;
        continue;
      }
    }
    if (ch === '\n') {
      out += '<br>';
      index++;
      continue;
    }
    let next = index + 1;
    while (next < text.length && !'\\`![<*_~\n'.includes(text[next])) next++;
    out += escapeHtml(text.slice(index, next));
    index = next;
  }
  return out;
}

function splitTableRow(line) {
  let value = line.trim();
  if (value.startsWith('|')) value = value.slice(1);
  if (value.endsWith('|') && !value.endsWith('\\|')) value = value.slice(0, -1);
  const cells = [];
  let cell = '';
  for (let index = 0; index < value.length; index++) {
    if (value[index] === '\\' && value[index + 1] === '|') {
      cell += '|';
      index++;
      continue;
    }
    if (value[index] === '|') {
      cells.push(cell.trim());
      cell = '';
      continue;
    }
    cell += value[index];
  }
  cells.push(cell.trim());
  return cells;
}

function isTableSeparator(line) {
  if (!line || !line.includes('-')) return false;
  const cells = splitTableRow(line);
  return cells.length > 0 && cells.every((cell) => /^:?-+:?$/.test(cell.trim()));
}

function isTableStart(lines, index) {
  const line = lines[index];
  if (!line || !line.includes('|')) return false;
  const next = lines[index + 1];
  return !!next && isTableSeparator(next) && splitTableRow(line).length === splitTableRow(next).length;
}

function isFence(line) {
  return /^ {0,3}(`{3,}|~{3,})/.test(line);
}

function isListMarker(line) {
  return /^ {0,3}([-*+]|\d+[.)])\s+/.test(line);
}

function isBlockStart(lines, index) {
  const line = lines[index];
  if (!line || !line.trim()) return true;
  if (isFence(line)) return true;
  if (/^ {0,3}#{1,6}(\s|$)/.test(line)) return true;
  if (/^ {0,3}>/.test(line)) return true;
  if (isListMarker(line)) return true;
  if (/^ {0,3}((\*\s*){3,}|(-\s*){3,}|(_\s*){3,})$/.test(line)) return true;
  if (isTableStart(lines, index)) return true;
  if (/^(?: {4}|\t)/.test(line)) return true;
  return false;
}

function plainInline(text) {
  return String(text == null ? '' : text)
    .replace(/!\[([^\]]*)\]\([^)]*\)/g, '$1')
    .replace(/\[([^\]]*)\]\([^)]*\)/g, '$1')
    .replace(/`([^`]*)`/g, '$1')
    .replace(/<[^>]+>/g, '')
    .replace(/[*_~]/g, '')
    .trim();
}

function slugifyHeading(text, context) {
  const base = plainInline(text)
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, '-')
    .replace(/^-+|-+$/g, '') || 'section';
  const count = (context.slugCounts[base] || 0) + 1;
  context.slugCounts[base] = count;
  return count === 1 ? base : `${base}-${count}`;
}

function renderHeading(level, raw, context) {
  const plain = plainInline(raw) || 'Section';
  const slug = slugifyHeading(plain, context);
  context.headings.push({ level, text: plain, id: slug });
  return `<div class="nova-anchor" id="${escapeAttr(slug)}"><h${level}>${renderInline(raw)}</h${level}></div>\n`;
}

function renderList(lines, start, context) {
  const first = /^(\s*)([-*+]|\d+[.)])\s+/.exec(lines[start]);
  const baseIndent = first[1].length;
  const ordered = /\d/.test(first[2]);
  const items = [];
  let index = start;
  while (index < lines.length) {
    const match = /^(\s*)([-*+]|\d+[.)])\s+(.*)$/.exec(lines[index]);
    if (!match) break;
    const indent = match[1].length;
    if (indent !== baseIndent) break;
    if (/\d/.test(match[2]) !== ordered) break;
    const itemLines = [match[3]];
    index++;
    while (index < lines.length) {
      const next = lines[index];
      const nextIndent = (next.match(/^(\s*)/) || ['', ''])[1].length;
      if (!next.trim()) {
        let cursor = index + 1;
        while (cursor < lines.length && !lines[cursor].trim()) cursor++;
        if (cursor >= lines.length) {
          index = cursor;
          break;
        }
        const following = lines[cursor];
        const followingMatch = /^(\s*)([-*+]|\d+[.)])\s+/.exec(following);
        const followingIndent = (following.match(/^(\s*)/) || ['', ''])[1].length;
        const sameList = followingMatch && followingIndent === baseIndent && /\d/.test(followingMatch[2]) === ordered;
        if (sameList) {
          index = cursor;
          break;
        }
        if (followingIndent > baseIndent) {
          itemLines.push('');
          index++;
          continue;
        }
        break;
      }
      const nextMatch = /^(\s*)([-*+]|\d+[.)])\s+/.exec(next);
      if (nextMatch && nextIndent === baseIndent) break;
      if (nextIndent > baseIndent) {
        const remove = Math.min(nextIndent, baseIndent + 2);
        itemLines.push(next.slice(remove));
        index++;
        continue;
      }
      if (!nextMatch && nextIndent <= baseIndent) {
        itemLines.push(next.trim());
        index++;
        continue;
      }
      break;
    }
    const task = /^\[([ xX])\]\s+(.*)$/.exec(itemLines[0] || '');
    if (task) {
      const checked = task[1].toLowerCase() === 'x';
      const taskIndex = context.tasks++;
      const continuation = itemLines.slice(1).join('\n');
      const body = renderInline(task[2]) + (continuation.trim() ? renderMarkdown(continuation, context) : '');
      items.push(
        `<li class="nova-task"><input type="checkbox" data-nova-input="task-${taskIndex}" data-nova-message='{"type":"toggleTask","index":${taskIndex}}'${checked ? ' checked' : ''}> ${body}</li>`,
      );
    } else {
      items.push(`<li>${renderMarkdown(itemLines.join('\n'), context)}</li>`);
    }
  }
  return { html: ordered ? `<ol>${items.join('')}</ol>\n` : `<ul>${items.join('')}</ul>\n`, next: index };
}

function renderTable(lines, start) {
  const headers = splitTableRow(lines[start]);
  const columnCount = headers.length;
  let index = start + 2;
  const rows = [];
  while (index < lines.length && lines[index].trim() && lines[index].includes('|')) {
    const cells = splitTableRow(lines[index]);
    while (cells.length < columnCount) cells.push('');
    rows.push(cells.slice(0, columnCount));
    index++;
  }
  const alignments = splitTableRow(lines[start + 1]).map((cell) => {
    const value = cell.trim();
    if (/^:-+:$/.test(value)) return 'center';
    if (/^-+:$/.test(value)) return 'right';
    if (/^:-+$/.test(value)) return 'left';
    return '';
  });
  const cellClass = (index) => (alignments[index] ? ` class="align-${alignments[index]}"` : '');
  let html = '<table><thead><tr>';
  headers.forEach((header, index) => {
    html += `<th${cellClass(index)}>${renderInline(header)}</th>`;
  });
  html += '</tr></thead><tbody>';
  for (const row of rows) {
    html += '<tr>';
    row.forEach((cell, index) => {
      html += `<td${cellClass(index)}>${renderInline(cell)}</td>`;
    });
    html += '</tr>';
  }
  html += '</tbody></table>\n';
  return { html, next: index };
}

function renderMarkdown(source, context) {
  const contextState = context || { headings: [], slugCounts: {}, tasks: 0 };
  const lines = String(source == null ? '' : source).replace(/\r\n?/g, '\n').split('\n');
  let html = '';
  let index = 0;
  while (index < lines.length) {
    const line = lines[index];
    if (!line.trim()) {
      index++;
      continue;
    }
    const fence = /^ {0,3}(`{3,}|~{3,})(.*)$/.exec(line);
    if (fence) {
      const marker = fence[1];
      const char = marker[0];
      const length = marker.length;
      const language = (fence[2].trim().split(/\s+/)[0] || '').replace(/[^A-Za-z0-9_+-]/g, '');
      const closing = new RegExp(`^ {0,3}\\${char}{${length},}\\s*$`);
      index++;
      const codeLines = [];
      while (index < lines.length && !closing.test(lines[index])) {
        codeLines.push(lines[index]);
        index++;
      }
      if (index < lines.length) index++;
      html += `<pre><code${language ? ` class="language-${escapeAttr(language)}"` : ''}>${escapeHtml(codeLines.join('\n'))}</code></pre>\n`;
      continue;
    }
    const indented = /^(?: {4}|\t)/.test(line);
    if (indented) {
      const codeLines = [];
      while (index < lines.length) {
        if (/^(?: {4}|\t)/.test(lines[index])) {
          codeLines.push(lines[index].replace(/^(?: {4}|\t)/, ''));
          index++;
          continue;
        }
        if (!lines[index].trim()) {
          let cursor = index + 1;
          while (cursor < lines.length && !lines[cursor].trim()) cursor++;
          if (cursor < lines.length && /^(?: {4}|\t)/.test(lines[cursor])) {
            codeLines.push('');
            index++;
            continue;
          }
        }
        break;
      }
      html += `<pre><code>${escapeHtml(codeLines.join('\n'))}</code></pre>\n`;
      continue;
    }
    const heading = /^ {0,3}(#{1,6})(?:\s+(.*?))?\s*#*\s*$/.exec(line);
    if (heading) {
      const level = heading[1].length;
      const text = (heading[2] || '').replace(/\s+#+\s*$/, '');
      html += renderHeading(level, text, contextState);
      index++;
      continue;
    }
    if (/^ {0,3}((\*\s*){3,}|(-\s*){3,}|(_\s*){3,})$/.test(line)) {
      html += '<hr>\n';
      index++;
      continue;
    }
    if (/^ {0,3}>/.test(line)) {
      const quoteLines = [];
      while (index < lines.length && /^ {0,3}>/.test(lines[index])) {
        quoteLines.push(lines[index].replace(/^ {0,3}>\s?/, ''));
        index++;
      }
      html += `<blockquote>${renderMarkdown(quoteLines.join('\n'), contextState)}</blockquote>\n`;
      continue;
    }
    if (isTableStart(lines, index)) {
      const table = renderTable(lines, index);
      html += table.html;
      index = table.next;
      continue;
    }
    if (isListMarker(line)) {
      const list = renderList(lines, index, contextState);
      html += list.html;
      index = list.next;
      continue;
    }
    if (index + 1 < lines.length && /^ {0,3}=+\s*$/.test(lines[index + 1])) {
      html += renderHeading(1, line.trim(), contextState);
      index += 2;
      continue;
    }
    if (
      index + 1 < lines.length
      && /^ {0,3}-+\s*$/.test(lines[index + 1])
      && !isTableStart(lines, index)
    ) {
      html += renderHeading(2, line.trim(), contextState);
      index += 2;
      continue;
    }
    const parts = [];
    while (index < lines.length && lines[index].trim() && !isBlockStart(lines, index)) {
      const rawLine = lines[index];
      let textLine = rawLine.trim();
      const hardBreak = / {2,}$/.test(rawLine) || /\\$/.test(textLine);
      if (/\\$/.test(textLine)) textLine = textLine.slice(0, -1);
      parts.push(`${renderInline(textLine)}${hardBreak ? '<br>' : ''}`);
      index++;
    }
    html += `<p>${parts.join(' ')}</p>\n`;
  }
  return html;
}

function renderDocument(source) {
  const text = String(source == null ? '' : source);
  const context = { headings: [], slugCounts: {}, tasks: 0 };
  const html = renderMarkdown(text, context);
  const lines = text ? text.replace(/\r\n?/g, '\n').split('\n').length : 0;
  const trimmed = text.trim();
  const words = trimmed ? trimmed.split(/\s+/).length : 0;
  return { html, headings: context.headings, taskCount: context.tasks, lines, words };
}

function renderOutline(headings, query) {
  const needle = String(query == null ? '' : query).trim().toLowerCase();
  const filtered = needle
    ? headings.filter((heading) => heading.text.toLowerCase().includes(needle))
    : headings;
  if (!filtered.length) {
    const message = headings.length
      ? 'No headings match this filter.'
      : 'No headings in this document.';
    return {
      html: `<p><span class="nova-muted">${message}</span></p>`,
      count: 0,
    };
  }
  let html = '<div class="nova-outline">\n';
  for (const heading of filtered) {
    const label = `${'#'.repeat(heading.level)} ${heading.text}`;
    html += `<button data-nova-goto-tab="preview" data-nova-scroll-to="${escapeAttr(heading.id)}">${escapeHtml(label)}</button>\n`;
  }
  html += '</div>\n';
  return { html, count: filtered.length };
}

function buildDocument(markdown, resourceName, outlineQuery) {
  const title = escapeHtml(resourceName || 'Markdown Preview');
  const source = String(markdown == null ? '' : markdown);
  const document = renderDocument(source);
  const query = String(outlineQuery == null ? '' : outlineQuery);
  const outline = renderOutline(document.headings, query);
  const preview = document.html.trim()
    ? document.html
    : '<p><span class="nova-muted">Nothing to preview yet. Start writing Markdown in the editor.</span></p>';
  const stats = `${document.lines} ${document.lines === 1 ? 'line' : 'lines'} · ${document.words} ${document.words === 1 ? 'word' : 'words'}`;
  return `<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="UTF-8">
<meta name="viewport" content="width=device-width, initial-scale=1.0">
<title>${title}</title>
</head>
<body>
<article class="markdown-body">
<div class="nova-toolbar" data-nova-toolbar="true">
  <div class="nova-tabs" data-nova-tab-group="main">
    <button data-nova-tab-group="main" data-nova-tab="preview" data-nova-active="true">Preview</button>
    <button data-nova-tab-group="main" data-nova-tab="outline">Outline</button>
    <button data-nova-tab-group="main" data-nova-tab="source">Source</button>
  </div>
  <button data-nova-message='{"type":"refresh"}'>Refresh</button>
  <span class="nova-muted">${escapeHtml(stats)}</span>
</div>
<div data-nova-tab-group="main" data-nova-tab-panel="preview">
${preview}</div>
<div data-nova-tab-group="main" data-nova-tab-panel="outline">
  <div class="nova-toolbar" data-nova-toolbar="true">
    <input type="search" data-nova-input="outline-filter" data-nova-message='{"type":"filterOutline"}' placeholder="Filter headings..." value="${escapeAttr(query)}" size="28">
    <span class="nova-muted">${outline.count} of ${document.headings.length} headings</span>
  </div>
  ${outline.html}</div>
<div data-nova-tab-group="main" data-nova-tab-panel="source">
  <pre><code class="language-markdown">${escapeHtml(source)}</code></pre>
</div>
</article>
</body>
</html>`;
}

function previewBaseName(document) {
  const fileName = String(document.fileName || 'Markdown');
  const base = fileName.split(/[\\/]/).pop() || 'Markdown';
  return base.replace(/\.[^.]+$/, '') || base;
}

function disposeAll() {
  for (const entry of Array.from(previews.values())) {
    try {
      entry.panel.dispose();
    } catch (_) {
      // ignore disposal errors during shutdown
    }
  }
  previews.clear();
}

function activate(context) {
  const activeMarkdownDocument = () => {
    const editor = nova.window.activeEditor;
    if (!editor || !editor.document) return null;
    return editor.document.languageId === 'markdown' ? editor.document : null;
  };

  const renderInto = (entry, document) => {
    const base = previewBaseName(document);
    entry.panel.title = `${base} Preview`;
    entry.panel.webview.html = buildDocument(document.getText(), base, entry.outlineQuery);
  };

  const findDocument = (entry) => {
    const editor = nova.window.activeEditor;
    if (editor && editor.document && editor.document.uri.toString() === entry.uri) {
      return editor.document;
    }
    return (
      nova.workspace.documents.find((candidate) => candidate.uri.toString() === entry.uri) || null
    );
  };

  const renderCurrent = (entry) => {
    const document = findDocument(entry);
    if (document) renderInto(entry, document);
  };

  const toggleTask = async (entry, index) => {
    const document = findDocument(entry);
    if (!document) return;
    const lines = String(document.getText() || '').split(/\r?\n/);
    let current = 0;
    for (let line = 0; line < lines.length; line++) {
      const match = /^(\s*(?:[-*+]|\d+[.)])\s+\[)([ xX])(\])/.exec(lines[line]);
      if (!match) continue;
      if (current === index) {
        const replacement = match[2] === ' ' ? 'x' : ' ';
        const edit = new nova.WorkspaceEdit();
        edit.replace(
          document.uri,
          new nova.Range(
            new nova.Position(line, match[1].length),
            new nova.Position(line, match[1].length + 1),
          ),
          replacement,
        );
        await nova.workspace.applyEdit(edit);
        return;
      }
      current++;
    }
  };

  const handleMessage = async (entry, message) => {
    let payload = message;
    if (typeof payload === 'string') {
      try {
        payload = JSON.parse(payload);
      } catch (_) {
        // keep plain string payloads
      }
    }
    if (payload === 'refresh') {
      renderCurrent(entry);
      return;
    }
    if (!payload || typeof payload !== 'object') return;
    const type = String(payload.type || '');
    if (type === 'refresh') {
      renderCurrent(entry);
      return;
    }
    if (type === 'filterOutline') {
      const value =
        payload.value !== undefined
          ? payload.value
          : payload.inputs && payload.inputs['outline-filter'];
      entry.outlineQuery = String(value == null ? '' : value);
      renderCurrent(entry);
      return;
    }
    if (type === 'toggleTask') {
      await toggleTask(entry, Number(payload.index) || 0);
    }
  };

  const openPreview = (preserveFocus, toSide) => {
    const document = activeMarkdownDocument();
    if (!document) {
      nova.window.warning('Open a Markdown file to preview it.');
      return;
    }
    const key = document.uri.toString();
    let entry = previews.get(key);
    if (!entry) {
      const base = previewBaseName(document);
      const panel = nova.window.createWebviewPanel(
        'nova.markdown.preview',
        `${base} Preview`,
        {
          viewColumn: toSide ? nova.ViewColumn.Two : nova.ViewColumn.One,
          preserveFocus: !!preserveFocus,
          enableScripts: false,
          enableCommandUris: false,
          enableForms: false,
          retainContextWhenHidden: true,
        },
      );
      entry = { key, panel, uri: key, outlineQuery: '' };
      previews.set(key, entry);
      panel.onDidDispose(() => {
        if (previews.get(key) === entry) previews.delete(key);
      });
      panel.webview.onDidReceiveMessage((message) => {
        handleMessage(entry, message).catch(() => {});
      });
    } else {
      entry.panel.reveal(toSide ? nova.ViewColumn.Two : undefined, !!preserveFocus);
    }
    renderInto(entry, document);
  };

  const closeFor = (document) => {
    const entry = previews.get(document.uri.toString());
    if (entry) entry.panel.dispose();
  };

  context.subscriptions.push(
    nova.commands.register('nova.markdown.openPreview', () => {
      openPreview(false, false);
    }),
    nova.commands.register('nova.markdown.openPreviewToSide', () => {
      openPreview(false, true);
    }),
    nova.commands.register('nova.markdown.togglePreview', () => {
      const document = activeMarkdownDocument();
      if (!document) {
        nova.window.warning('Open a Markdown file to preview it.');
        return;
      }
      if (previews.has(document.uri.toString())) closeFor(document);
      else openPreview(false, false);
    }),
    nova.commands.register('nova.markdown.refreshPreview', () => {
      for (const entry of previews.values()) {
        const document = nova.workspace.documents.find(
          (candidate) => candidate.uri.toString() === entry.uri,
        );
        if (document) renderInto(entry, document);
      }
    }),
    nova.workspace.onDidChangeDocument((event) => {
      const entry = previews.get(event.document.uri.toString());
      if (entry) renderInto(entry, event.document);
    }),
    nova.window.onDidChangeActiveEditor((editor) => {
      if (!editor || !editor.document) return;
      const entry = previews.get(editor.document.uri.toString());
      if (entry) renderInto(entry, editor.document);
    }),
    nova.workspace.onDidCloseDocument((document) => {
      const key = document.uri.toString();
      const entry = previews.get(key);
      if (!entry) return;
      previews.delete(key);
      entry.panel.dispose();
    }),
    { dispose: disposeAll },
  );
}

function deactivate() {
  disposeAll();
}

const testExports = {
  renderMarkdown,
  renderDocument,
  renderOutline,
  renderInline,
  buildDocument,
  sanitizeUrl,
};

module.exports = { activate, deactivate, _test: testExports };
