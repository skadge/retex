// The commit dialog of a project from GitLab: the changed files, the
// message, where the commit goes (the branch, or a new branch with a merge
// request), and, when the branch changed the same lines, what to keep.
// The editor (editor.js) does the work; this shows it and asks.

const $ = (id) => document.getElementById(id);

const el = (tag, props = {}, ...children) => {
  const e = document.createElement(tag);
  for (const [k, v] of Object.entries(props)) {
    if (k === 'class') e.className = v;
    else if (k.startsWith('on')) e.addEventListener(k.slice(2), v);
    else if (v !== undefined && v !== false) e.setAttribute(k, v === true ? '' : v);
  }
  e.append(...children.filter((c) => c !== null && c !== undefined && c !== false));
  return e;
};

const KINDS = { added: 'Added', modified: 'Changed', deleted: 'Deleted', renamed: 'Renamed' };
const files = (n) => (n === 1 ? '1 file' : `${n} files`);

/// A name for a new branch: `retex-` and the date and time.
export function branchName(now = new Date()) {
  const pad = (n) => String(n).padStart(2, '0');
  return `retex-${now.getFullYear()}-${pad(now.getMonth() + 1)}-${pad(now.getDate())}-${pad(now.getHours())}${pad(now.getMinutes())}`;
}

export function commitDialog() {
  const dialog = $('commit-dialog');
  const body = $('commit-body');
  let answer = null;
  dialog.addEventListener('close', () => answer?.(null));

  const open = () => {
    if (!dialog.open) dialog.showModal();
  };
  const head = (title) => el('h2', { id: 'commit-title' }, title);
  const closeButton = (label = 'Close') => el('button', { type: 'button', onclick: () => dialog.close() }, label);

  return {
    get open() {
      return dialog.open;
    },

    /// While the branch is checked.
    checking(project, branch) {
      body.replaceChildren(head(`Commit to ${project}`),
        el('p', { class: 'commit-note', 'aria-live': 'polite' }, `Checking ${branch} on GitLab…`),
        el('div', { class: 'commit-buttons' }, closeButton('Cancel')));
      open();
    },

    /// Asks for the commit: `list` the changes (`{ kind, path, from }`);
    /// `took` the files taken from the branch, `merged` those merged with
    /// the changes here; `conflicts` the paths changed on both sides in
    /// the same places; `canPush` whether the branch takes commits, else
    /// `why` not. Resolves to `{ message, newBranch, theirs }` (`newBranch`
    /// empty for the branch, `theirs` the conflicting paths to take from
    /// the branch), or null if cancelled.
    ask({ project, branch, list, took = [], merged = [], conflicts = [], canPush = true, why = '' }) {
      const items = list.map((c) => el('li', {},
        el('span', { class: `kind ${c.kind}` }, KINDS[c.kind]),
        el('span', { class: 'path', title: c.path }, c.from ? `${c.from} → ${c.path}` : c.path)));
      const parts = [head(`Commit to ${project}`)];
      if (conflicts.length) {
        // Nothing taken in yet: that waits for the choices below.
        const also = took.length || merged.length
          ? ` Committing to ${branch} also takes in the other ${files(took.length + merged.length)} they change.` : '';
        parts.push(el('p', { class: 'commit-note' }, `${branch} has new commits on GitLab.${also}`));
      } else if (took.length || merged.length) {
        const said = [];
        if (took.length) said.push(`took in ${files(took.length)} changed there`);
        if (merged.length) said.push(`merged your changes with theirs in ${merged.join(', ')}`);
        parts.push(el('p', { class: 'commit-note' }, `${branch} had new commits on GitLab: the editor ${said.join(' and ')}.`));
      }
      parts.push(el('ul', { class: 'commit-files', 'aria-label': 'Changed files' }, ...items));
      const message = el('textarea', { id: 'commit-message', name: 'message', rows: '3', required: true, placeholder: 'What changed, in a line or two' });
      parts.push(el('label', { for: 'commit-message', class: 'commit-label' }, 'Message'), message);

      // Conflicts: per file, keep mine or take theirs; or a new branch.
      const choices = new Map();
      if (conflicts.length) {
        const rows = conflicts.map((path) => {
          const name = `conflict-${path}`;
          const row = el('li', {},
            el('span', { class: 'path', title: path }, path),
            el('label', {}, el('input', { type: 'radio', name, value: 'mine', checked: true }), ' Keep mine'),
            el('label', {}, el('input', { type: 'radio', name, value: 'theirs' }), ' Take theirs'));
          choices.set(path, () => row.querySelector('input:checked').value);
          return row;
        });
        parts.push(el('div', { class: 'commit-conflicts' },
          el('p', {}, `These files changed on ${branch} too, in the same places as here:`),
          el('ul', {}, ...rows),
          el('p', { class: 'commit-hint' }, 'Kept versions replace theirs in the commit. To leave theirs alone, commit to a new branch: the merge request shows both.')));
      }

      const suggested = branchName();
      const toBranch = el('input', { type: 'radio', name: 'target', value: 'branch', id: 'target-branch', checked: canPush, disabled: !canPush });
      const toNew = el('input', { type: 'radio', name: 'target', value: 'new', id: 'target-new', checked: !canPush });
      const newName = el('input', { type: 'text', id: 'new-branch', value: suggested, spellcheck: 'false', 'aria-label': 'Name of the new branch' });
      parts.push(el('fieldset', { class: 'commit-target' },
        el('legend', {}, 'Where'),
        el('label', { for: 'target-branch' }, toBranch, ` To ${branch}`, !canPush && why ? el('span', { class: 'commit-hint' }, ` (${why})`) : null),
        el('label', { for: 'target-new' }, toNew, ' To a new branch, with a merge request into ', branch),
        el('span', { class: 'new-branch' }, newName)));

      const error = el('p', { class: 'commit-error', 'aria-live': 'polite' });
      const submit = el('button', { type: 'submit', class: 'primary' }, 'Commit');
      parts.push(error, el('div', { class: 'commit-buttons' }, closeButton('Cancel'), submit));
      const form = el('form', {
        onsubmit: (e) => {
          e.preventDefault();
          const text = message.value.trim();
          if (!text) {
            error.textContent = 'Write a message for the commit.';
            message.focus();
            return;
          }
          const newBranch = toNew.checked ? newName.value.trim() : '';
          if (toNew.checked && !/^[\w./-]+$/.test(newBranch)) {
            error.textContent = 'Give the new branch a name of letters, digits, “-”, “_”, “.” or “/”.';
            newName.focus();
            return;
          }
          const theirs = [...choices].filter(([, value]) => value() === 'theirs').map(([path]) => path);
          const resolve = answer;
          answer = null;
          resolve({ message: text, newBranch, theirs });
        },
      }, ...parts);
      body.replaceChildren(form);
      open();
      message.focus();
      return new Promise((resolve) => {
        answer = resolve;
      });
    },

    /// While the commit is sent.
    busy(text) {
      body.querySelectorAll('button, input, textarea').forEach((e) => {
        e.dataset.wasDisabled = String(e.disabled);
        e.disabled = true;
      });
      const error = body.querySelector('.commit-error');
      if (error) error.textContent = text;
    },

    /// The commit refused (`message`): the form again, a new branch chosen
    /// if `newBranch`; resolves as `ask` does.
    retry(message, { newBranch = false } = {}) {
      body.querySelectorAll('button, input, textarea').forEach((e) => {
        e.disabled = e.dataset.wasDisabled === 'true';
      });
      if (newBranch) {
        $('target-branch').disabled = true;
        $('target-new').checked = true;
      }
      body.querySelector('.commit-error').textContent = message;
      return new Promise((resolve) => {
        answer = resolve;
      });
    },

    /// The end: `nodes` said, with a Close button.
    done(title, ...nodes) {
      body.replaceChildren(head(title), el('p', { class: 'commit-note' }, ...nodes),
        el('div', { class: 'commit-buttons' }, closeButton()));
      open();
      body.querySelector('.commit-buttons button').focus();
    },
  };
}
