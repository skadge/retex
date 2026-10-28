// The Projects page: the projects kept in this browser, new ones from the
// examples, and projects imported from GitLab. The editor (editor.js)
// owns the projects; it hands this page what it needs (`ctx`).

import { EXAMPLES } from './examples.js';
import { Api, GITLAB, APPLICATIONS, parseLink, projectKey, GitLabError } from './gitlab.js';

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

/// Where a project comes from, in words.
function originText(meta) {
  if (!meta.origin) return 'In this browser';
  const { instance, path, ref } = meta.origin;
  const where = instance === GITLAB ? path : `${new URL(instance).host}/${path}`;
  return `GitLab · ${where} · ${ref}`;
}

/// A sheet of paper: the project's first page, or its name set as a title.
function sheet(name, thumb) {
  if (thumb) return el('span', { class: 'sheet-face page' }, el('img', { src: thumb, alt: '' }));
  return el('span', { class: 'sheet-face blank' }, el('span', { class: 'sheet-title' }, name));
}

/// The page, wired to the editor through `ctx`:
/// - `list()`: the projects, `[{ key, name, origin, opened, files, size, thumb }]`;
/// - `current()`: the open project's key;
/// - `open(key)`, `rename(key, name)`, `remove(key)`;
/// - `fromExample(name)`, `blank()`: new local projects, opened;
/// - `openGitLab(link, progress)`: whether the project opened
///   (`progress(text, failed)`: what it does, why it failed);
/// - `tokenFor(instance)`, `signIn(instance)`, `signOut(instance)`;
/// - `menu(anchor, fill)`: the editor's menus;
/// - `closed()`: called when the page gives way to the editor.
export function projectsPage(ctx) {
  const page = $('projects-page');
  let searchTimer = null;
  let searchToken = 0;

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
            if (p.origin) {
              item('Open on GitLab', () => window.open(`${p.origin.webUrl}/-/tree/${encodeURIComponent(p.origin.ref)}`, '_blank', 'noopener'));
            }
            item('Remove from this browser', async () => {
              const lost = p.origin ? 'Edits not committed are lost.' : 'Its files are deleted.';
              if (!confirm(`Remove ${p.name}? ${lost}`)) return;
              await ctx.remove(p.key);
              renderShelf();
              renderGitLab();
            }, { danger: true });
          });
        },
      }, '⋯');
      const facts = [files(p.files), `opened ${ago(p.opened)}`].join(', ');
      shelf.append(el('li', { class: p.key === current ? 'project current' : 'project' },
        el('button', { class: 'open', type: 'button', onclick: () => ctx.open(p.key) },
          sheet(p.name, p.thumb),
          el('span', { class: 'project-name' }, p.name),
          el('span', { class: 'project-origin' }, originText(p)),
          el('span', { class: 'project-facts' }, p.key === current ? `Open now, ${facts}` : facts)),
        more));
    }
  }

  function renderNew() {
    $('new-projects').replaceChildren(...Object.entries(EXAMPLES).map(([name, example]) => el('li', {},
      el('button', { type: 'button', onclick: () => ctx.fromExample(name) },
        el('span', { class: 'example-name' }, example.label),
        el('span', { class: 'example-facts' }, example.facts ?? files(Object.keys(example.files).length))))));
  }

  /// Opens a project of GitLab, what it does shown at the top of the
  /// GitLab part meanwhile (downloading a large repository takes a while),
  /// and why it failed, if it did.
  async function openFromGitLab(link) {
    const box = $('gitlab-import');
    box.querySelector('.opening')?.remove();
    const step = el('span', { class: 'opening-step' }, 'Looking up the project');
    const shown = el('div', { class: 'opening', role: 'status' },
      el('span', { class: 'opening-head' }, el('span', { class: 'spinner', 'aria-hidden': 'true' }), `Opening ${link.path}`),
      step,
      el('span', { class: 'opening-note' },
        'Every file of the project is downloaded once, then kept in this browser: a large repository can take a minute or two.'));
    box.prepend(shown);
    const ok = await ctx.openGitLab(link, (text, failed) => {
      step.textContent = text.charAt(0).toUpperCase() + text.slice(1);
      shown.classList.toggle('failed', !!failed);
    });
    if (ok) shown.remove();
    return ok;
  }

  /// The GitLab part: signing in, the user's projects, opening by address.
  async function renderGitLab() {
    const box = $('gitlab-import');
    const token = await ctx.tokenFor(GITLAB);
    const known = new Set((await ctx.list()).map((p) => p.key));
    const address = el('form', {
      class: 'address',
      onsubmit: async (e) => {
        e.preventDefault();
        const text = e.target.elements.address.value;
        const link = parseLink(text);
        const note = e.target.querySelector('.form-note');
        if (!link) {
          note.textContent = 'Give a project’s address, or group/project for gitlab.com.';
          return;
        }
        note.textContent = '';
        await openFromGitLab(link);
      },
    },
    el('label', { for: 'gitlab-address' }, 'Open a project by its address'),
    el('span', { class: 'address-row' },
      el('input', {
        id: 'gitlab-address', name: 'address', type: 'text', autocomplete: 'off', spellcheck: 'false',
        placeholder: 'https://gitlab.com/group/project, or group/project',
      }),
      el('button', { type: 'submit' }, 'Open')),
    el('span', { class: 'form-note', 'aria-live': 'polite' }));

    if (!token) {
      box.replaceChildren(
        el('p', {}, 'Sign in to list your projects on gitlab.com and open them here, then commit your edits back from the editor.'),
        el('p', {}, el('button', { class: 'primary', type: 'button', onclick: () => ctx.signIn(GITLAB) }, 'Sign in with GitLab')),
        address);
      return;
    }
    const api = new Api(GITLAB, token);
    const who = el('span', {}, 'Signed in to gitlab.com');
    const results = el('ul', { class: 'remote-list', 'aria-live': 'polite' });
    const search = el('input', {
      type: 'search', placeholder: 'Search your projects', 'aria-label': 'Search your GitLab projects',
      oninput: () => {
        clearTimeout(searchTimer);
        searchTimer = setTimeout(() => list(search.value.trim()), 350);
      },
    });
    box.replaceChildren(
      el('p', { class: 'account' }, who, ' ',
        el('button', {
          class: 'link', type: 'button',
          onclick: async () => {
            await ctx.signOut(GITLAB);
            renderGitLab();
          },
        }, 'Sign out')),
      search, results, address);
    const user = api.json('user').then((u) => {
      who.textContent = `Signed in to gitlab.com as ${u.name} (@${u.username})`;
      return u;
    }, () => null);

    async function list(query) {
      const mine = ++searchToken;
      results.replaceChildren(el('li', { class: 'remote-note' }, 'Loading your projects…'));
      let projects;
      try {
        const q = new URLSearchParams({ membership: 'true', simple: 'true', order_by: 'last_activity_at', per_page: '20' });
        if (query) q.set('search', query);
        projects = await api.json(`projects?${q}`);
      } catch (e) {
        if (mine === searchToken) results.replaceChildren(el('li', { class: 'remote-note' }, e instanceof GitLabError ? e.message : String(e)));
        return;
      }
      // The user's own projects without their namespace.
      const own = `${(await user)?.username ?? ''}/`;
      if (mine !== searchToken) return;
      if (!projects.length) {
        results.replaceChildren(el('li', { class: 'remote-note' }, query ? `No project of yours matches “${query}”.` : 'You have no projects on gitlab.com yet.'));
        return;
      }
      results.replaceChildren(...projects.map((p) => {
        const link = { instance: GITLAB, path: p.path_with_namespace, ref: '' };
        const here = known.has(projectKey(link));
        const where = p.path_with_namespace.startsWith(own) ? [] : [p.path_with_namespace.split('/').slice(0, -1).join('/')];
        const active = p.last_activity_at ? [`active ${ago(Date.parse(p.last_activity_at))}`] : [];
        return el('li', {},
          el('span', { class: 'remote-name', title: p.path_with_namespace }, p.name),
          el('span', { class: 'remote-path' }, [...where, ...active].join(', ')),
          el('button', {
            type: 'button',
            onclick: async (e) => {
              e.target.disabled = true;
              e.target.textContent = 'Opening…';
              if (!await openFromGitLab(link)) {
                e.target.disabled = false;
                e.target.textContent = here ? 'Open' : 'Import';
              }
            },
          }, here ? 'Open' : 'Import'));
      }));
    }
    list('');
  }

  function show(visible) {
    const was = !page.hidden;
    page.hidden = !visible;
    document.body.classList.toggle('on-projects', visible);
    $('projects-button').setAttribute('aria-expanded', String(visible));
    if (visible) {
      renderShelf();
      renderNew();
      renderGitLab();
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
