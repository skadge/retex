// The Projects page: the projects kept in this browser, and new ones,
// blank or from the examples. The editor (editor.js) owns the projects;
// it hands this page what it needs (`ctx`).

import { EXAMPLES } from './examples.js';

const $ = (id) => document.getElementById(id);

/// `n` units ago, in words.
export function ago(time, now = Date.now()) {
  const s = Math.max(0, (now - time) / 1000);
  const unit = (n, word) => `${n} ${word}${n === 1 ? '' : 's'} ago`;
  if (s < 60) return 'just now';
  if (s < 3600) return unit(Math.floor(s / 60), 'minute');
  if (s < 86400) return unit(Math.floor(s / 3600), 'hour');
  if (s < 86400 * 30) return unit(Math.floor(s / 86400), 'day');
  return new Date(time).toLocaleDateString(undefined, { year: 'numeric', month: 'short', day: 'numeric' });
}

const files = (n) => (n === 1 ? '1 file' : `${n} files`);

const el = (tag, props = {}, ...children) => {
  const e = document.createElement(tag);
  for (const [k, v] of Object.entries(props)) {
    if (k === 'class') e.className = v;
    else if (k.startsWith('on')) e.addEventListener(k.slice(2), v);
    else if (v !== undefined && v !== false) e.setAttribute(k, v === true ? '' : v);
  }
  e.append(...children.filter((c) => c !== null && c !== undefined));
  return e;
};

/// A sheet of paper: the project's first page, or its name set as a title.
function sheet(name, thumb) {
  if (thumb) return el('span', { class: 'sheet-face page' }, el('img', { src: thumb, alt: '' }));
  return el('span', { class: 'sheet-face blank' }, el('span', { class: 'sheet-title' }, name));
}

/// The page, wired to the editor through `ctx`:
/// - `list()`: the projects, `[{ key, name, opened, files, size, thumb }]`;
/// - `current()`: the open project's key;
/// - `open(key)`, `rename(key, name)`, `remove(key)`;
/// - `fromExample(name)`, `blank()`: new local projects, opened;
/// - `menu(anchor, fill)`: the editor's menus;
/// - `closed()`: called when the page gives way to the editor.
export function projectsPage(ctx) {
  const page = $('projects-page');

  async function renderShelf() {
    const list = (await ctx.list()).sort((a, b) => b.opened - a.opened);
    const current = ctx.current();
    const shelf = $('shelf');
    shelf.replaceChildren();
    for (const p of list) {
      const more = el('button', {
        class: 'more', type: 'button', 'aria-label': `Actions for ${p.name}`,
        onclick: (e) => {
          e.stopPropagation();
          ctx.menu(more, (item) => {
            item('Rename', async () => {
              const name = prompt('Name of the project:', p.name)?.trim();
              if (name) {
                await ctx.rename(p.key, name);
                renderShelf();
              }
            });
            item('Remove from this browser', async () => {
              if (!confirm(`Remove ${p.name}? Its files are deleted.`)) return;
              await ctx.remove(p.key);
              renderShelf();
            }, { danger: true });
          });
        },
      }, '⋯');
      const facts = [files(p.files), `opened ${ago(p.opened)}`].join(', ');
      shelf.append(el('li', { class: p.key === current ? 'project current' : 'project' },
        el('button', { class: 'open', type: 'button', onclick: () => ctx.open(p.key) },
          sheet(p.name, p.thumb),
          el('span', { class: 'project-name' }, p.name),
          el('span', { class: 'project-facts' }, p.key === current ? `Open now, ${facts}` : facts)),
        more));
    }
  }

  function renderNew() {
    $('new-projects').replaceChildren(...Object.entries(EXAMPLES).map(([name, example]) => el('li', {},
      el('button', { type: 'button', onclick: () => ctx.fromExample(name) },
        el('span', { class: 'example-name' }, example.label),
        el('span', { class: 'example-facts' }, files(Object.keys(example.files).length))))));
  }

  function show(visible) {
    const was = !page.hidden;
    page.hidden = !visible;
    document.body.classList.toggle('on-projects', visible);
    $('projects-button').setAttribute('aria-expanded', String(visible));
    if (visible) {
      renderShelf();
      renderNew();
      $('projects-title').focus();
    } else if (was) {
      ctx.closed?.();
    }
  }

  /// The page follows the address (`#projects`), so that Back leaves it
  /// when the button opened it (its own history entry, `{ projects }`).
  const route = () => {
    const visible = location.hash === '#projects';
    if (visible !== !page.hidden) show(visible);
  };
  addEventListener('hashchange', route);
  addEventListener('popstate', route);
  $('projects-button').addEventListener('click', () => {
    if (location.hash === '#projects') {
      close();
      return;
    }
    history.pushState({ projects: true }, '', `${location.pathname}${location.search}#projects`);
    route();
  });
  $('projects-close').addEventListener('click', () => close());
  $('blank-project').addEventListener('click', () => ctx.blank());
  page.addEventListener('keydown', (e) => { if (e.key === 'Escape' && !document.querySelector('.menu')) close(); });

  /// Back to the editor.
  function close() {
    if (location.hash !== '#projects') return;
    if (history.state?.projects) history.back();
    else {
      history.replaceState(null, '', location.pathname + location.search);
      route();
    }
  }

  route();
  return { close, refresh: () => { if (!page.hidden) renderShelf(); } };
}
