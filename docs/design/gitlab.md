# Projects from GitLab in the browser editor

Status: in progress (2026-10-27), on the `gitlab-storage` branch.
Done: loading projects (step 1), signing in with OAuth (the editor's
application on gitlab.com, PKCE), the Projects page (on main), commits
to the branch or to a new branch with a merge request (step 2), and
keeping up with the branch, merges and conflicts included (step 3).
Next: step 4, then editing together (`collaboration.md`).

The goal: open a GitLab repository in the browser editor
(`docs/design/browser.md`), edit and build it there, and commit the
changes back, as one does with a project on Overleaf, with no server of
ours. The editor stays a static page on GitLab Pages; GitLab is where the
files live. Editing together (`docs/design/collaboration.md`) would come
later, on top of this.

GitLab has no extensions that add pages or buttons to its own interface,
so this is not a plugin: the editor talks to GitLab's REST API from the
browser, and a link opens a repository in it.

## What GitLab allows from a page

Checked on gitlab.com (2026-10-27) with requests from the editor's
origin:

- **The REST API** (`/api/v4/…`) answers requests from any origin
  (`Access-Control-Allow-Origin: *`), `Authorization` header included,
  for every method, and exposes the pagination headers and the blob and
  commit ids of raw files. Repository archives (`repository/archive`)
  and raw files too.
- **OAuth's token endpoint** (`/oauth/token`) answers from any origin as
  well, so a page can sign in with the authorization code flow and PKCE,
  without a client secret (a "non-confidential" application).
- **Git itself** (`/info/refs`, `git-upload-pack`) does not: a git client
  in the browser (isomorphic-git) would need a proxy. The API is enough.
- The page is cross-origin isolated (COOP/COEP from the service worker):
  CORS requests are allowed under COEP, and the service worker leaves
  requests to other origins alone. COOP `same-origin` cuts a popup off
  from its opener, so signing in is a redirect of the whole page, not a
  popup.

- **Rate limits.** Requests without a token count against
  gitlab.com's limit for unauthenticated traffic by IP address
  (`RateLimit-Name: unauthenticated_traffic_per_ip`), and it is low: from
  one address, after about a dozen API requests in an hour (the checks
  above and one project loaded), every request was refused for the rest
  of the hour (`429`, `Retry-After` until the full hour). Behind a shared
  address (a university, a company) it would be gone before anyone
  starts. So opening a public project without signing in is a
  convenience that may fail, not the normal way: the editor says when to
  try again and offers to sign in. Requests with a token count against
  the user's own, much higher, limits.

Self-managed GitLab instances answer the API's CORS requests the same
way by default (to check on one), but each needs its own OAuth
application (below).

## What the user sees

- A link opens a project: `https://…/?gitlab=group/project` (gitlab.com),
  with `&ref=BRANCH` and `&main=paper.tex` optional, or
  `?gitlab=https://gitlab.example.org/group/project` for another
  instance. A badge for the README makes the link (the editor shows the
  Markdown for it); a bookmarklet opens the GitLab page one is on.
- A public project can open without signing in, read-only (it builds,
  and the edits stay in the browser), within gitlab.com's limits for
  requests without an account (above). A private one, or a commit, asks
  to sign in with GitLab.
- The header shows the project, the branch and the state: up to date,
  `3 changed files`, or `the branch has new commits`.
- **Commit** lists the changed files (added, modified, deleted, renamed),
  asks for a message, and commits them to the branch, in one commit. When
  the branch cannot take it (protected, no permission, or changed in a
  way that conflicts), the dialog offers a new branch and a merge request
  instead.
- The edits not committed are kept in the browser (IndexedDB) and survive
  a reload or a closed tab, as now.
- The editor keeps several projects, local ones and those opened from
  GitLab, on a Projects page (`web/projects.js`, at `#projects`): each
  shown as its first page (a small image kept after each build), with
  new projects (blank or from an example) and, signed in to gitlab.com,
  the user's GitLab projects to import, or any project by its address.

## Loading a project

1. `GET /projects/:id` (`:id` is the URL-encoded path): the default
   branch, the permissions (`permissions.project_access`, to know whether
   commits can go to the branch).
2. `GET /projects/:id/repository/branches/:ref`: the commit, which
   becomes the project's **base**.
3. `GET /projects/:id/repository/tree?ref=COMMIT&recursive=true`,
   paginated (100 entries a page): every file's path, mode and blob id
   (the git SHA-1 of its contents). Submodules are listed but not loaded.
4. The files' contents, either:
   - one archive: `repository/archive.tar.gz?sha=COMMIT`, unpacked in the
     page (`DecompressionStream('gzip')` and a tar reader of about 50
     lines), or
   - one request per file (`repository/blobs/:sha/raw`), eight at a time,
     for small projects or when the archive is refused (gitlab.com limits
     archive downloads more strictly than other requests).

   Asking for the archive by commit, not branch, keeps the tree and the
   contents consistent.
5. Files over 10 MB are skipped with a note (datasets, videos), and the
   project is refused over 200 MB (both limits to tune): the files go
   into the engine's in-memory file system for each build. Later, files
   could be fetched when retex reads them, as the TeX tree's are.
   Git LFS: archives include LFS objects by default; raw blobs are LFS
   pointers, so those files go through
   `repository/files/:path/raw?lfs=true`.

The main file: `&main=` if given, else the one remembered for the
project, else the top-level `.tex` file with `\documentclass` (the one
named `main.tex` if several). The PDF and the auxiliary files are never
committed: they live in the engine's file system, not the project.

## Changes and base

The stored project keeps, besides its files:

- the instance, the project, the branch;
- the base commit and, for each file, its blob id at the base.

A file is changed when the git blob id of its contents
(`SHA-1("blob " + length + "\0" + bytes)`, Web Crypto) differs from its
base's, added when it has none, deleted when the base has a file that is
gone. A rename is a deletion and an addition with the same blob id. No
copy of the base is needed for that; for the merge below, the base's
contents of the changed files are kept as well (they are loaded anyway).

Line endings: CodeMirror turns `\r\n` into `\n`, so a file written back
as edited would differ on every line. A text file therefore keeps the
line ending it had at the base, and is written back with it; an
unchanged file then keeps its blob id.

## Committing

`POST /projects/:id/repository/commits` makes one commit from a list of
actions (`create`, `update`, `delete`, `move`, contents in base64), on
`branch`; with `start_sha`, on a new branch from that commit. Before it
(`catchUp` in `web/gitlab.js`):

1. `GET …/branches/:ref`: the head, and `can_push` (false for a
   protected branch or a role that cannot push). If the head is the
   base, commit.
2. Otherwise the tree at the head (`GET …/tree?ref=HEAD`, as when
   loading) against the base's blob ids: the files the branch changed
   since the base, without the compare API (whose diffs can be cut
   short).
   - Changed there only: taken in (loaded, by blob).
   - Changed on both sides: the same now, or a three-way merge of the
     text file (base, theirs, ours; `web/merge.js`), line by line.
     Without overlapping changes it merges silently; with overlaps, or a
     file deleted on one side, or a binary file, it is in conflict.
   - Without conflicts, all of it is taken in and the base moves to the
     head before the dialog opens. With conflicts nothing is taken in
     yet: the dialog lists the files and offers, for each, keep mine or
     take theirs (then everything is taken in and the commit goes to the
     branch), or a commit to a new branch from the old base with a merge
     request (`POST …/merge_requests`), where GitLab shows the conflict.
     No conflict markers in the editor in the first version.
3. After the commit, its id becomes the base, and every committed file's
   blob id its base. A commit to a new branch moves the project to that
   branch.

`last_commit_id` (on `update`, `delete` and `move`) is not sent: what
GitLab compares it with (the base, or each file's last commit) was not
checked against gitlab.com. Instead the commit's parent tells whether
someone committed between the check and the commit; the dialog then
says to check the commit on GitLab, and the next check takes in what is
missing (the tree is compared again).

The same check runs when a stored project is opened again and, while it
is open, every two minutes and when the tab becomes visible (signed in
only, given gitlab.com's limits without an account): new commits on the
branch are taken in at once when they touch no file changed here,
otherwise the note under the files says so and the next commit merges.

When the user cannot push to the branch (`project_access` below
Developer, or a protected branch, which the commit's `403` tells), the
commit goes to a new branch with a merge request. Forking a project one
cannot write to at all is out of scope: such a project is read-only, its
edits downloadable.

## Signing in

OAuth 2 with PKCE, as a non-confidential application:

- registered once on gitlab.com (by the retex group), with the site's URL
  as redirect URI (and `http://localhost:8000/` for development); its
  client id is public and goes into the site. Registering it is the one
  step that needs an account owner, not code.
- The page redirects to `/oauth/authorize` with a random `state` and the
  PKCE challenge (both in `sessionStorage`), comes back with a code, and
  exchanges it at `/oauth/token`. The project being opened and the
  unsaved edits are in IndexedDB already, so the round trip loses nothing.
- **Scopes.** Reading needs `read_api` (or possibly `read_repository`,
  which covers the repository files API; to check for the tree);
  committing needs `api`, as `write_repository` is only for git over
  HTTP. `api` is broad (every project, every endpoint the user can use),
  so the editor signs in with `read_api` and asks again, for `api`, at
  the first commit.
- Access tokens last two hours. The refresh token renews them
  (`grant_type=refresh_token`; what GitLab requires of a non-confidential
  client there, to check); without it, a new sign-in, which is a redirect
  and nothing more if the user is still signed in to GitLab.
- **Where the token is kept.** In IndexedDB, per instance, so that a
  reload does not sign out. Any script of the page can read it, so the
  page loads only scripts it trusts: CodeMirror, pdf.js and markdown-it
  come from cdnjs with `integrity` hashes (pdf.js's worker is fetched
  with its hash and started from that copy, as `importScripts` checks
  none). A Sign out item revokes the token (`/oauth/revoke`) and removes
  it.
- **Other instances.** A self-managed instance needs its own application.
  The editor asks for the instance's URL and a client id (its admin, or
  the user, registers an application with the site's redirect URI), and
  remembers them; or, more simply, a personal access token pasted into
  the editor, kept the same way.

## Code

- `web/gitlab.js`: the API (fetch with the token, pagination, retries,
  errors in words), sign-in, loading, the blob ids, the tar reader, the
  comparison and the commit. As little DOM as possible, so that its parts
  are tested with Node (`node --test`, with `fetch` replaced) without a
  browser.
- `web/merge.js`: the line diff (Myers) and the three-way merge.
- `web/commit.js`: the commit dialog.
- `web/editor.js`: the changes tracked as files change (the Commit
  button counts them, the file list marks them), the branch checked,
  the commit flow, the `?gitlab=` link.
- `web/test/`: Node tests (`xtask ci` runs them), against
  `fake-gitlab.mjs`, a fake of the API over a real git repository (its
  commits are written with git's plumbing), which also runs as a server
  for trying the editor without gitlab.com.
- `web/worker.js`: unchanged; it gets the project's files as now.

## Steps

1. **Read-only**: open a project from a link, build it, keep it; the
   store with several projects and the list in the header; a personal
   access token pasted into the editor (no OAuth application needed, so
   this works from the start and on any instance). The tar reader,
   tests.
2. **Sign-in and commits**: the OAuth application, PKCE, the token kept
   and renewed; changed files, the commit dialog, commits to the branch,
   new branch and merge request; integrity hashes for the CDN scripts.
3. **Keeping up with the branch**: the comparison, new commits taken in,
   the three-way merge and its conflicts.
4. **More**: other instances (client id or access token), the README
   badge and the bookmarklet, files over the limits fetched when read,
   a diff view of the changes before committing.

Each step is usable alone; step 1 needs no OAuth application.

## Risks and open questions

- The scopes: `api` is the only one that can commit, and users may not
  want to give an editor that much. A project access token (scoped to one
  project, `api` included) pasted by a maintainer is the narrower option
  GitLab offers.
- The token in the page: a script injected into it (a compromised CDN, an
  XSS in what the editor renders) could use it. Integrity hashes limit
  the first; the HTML and Markdown previews are already drawn in a frame
  sandboxed without scripts.
- gitlab.com's rate limits: very low without an account (above), so
  signing in is the normal way; with a token, loading by blob is the
  fallback when archives are refused, and a project is loaded once, then
  kept.
- Large repositories (theses with many figures): the limits above, then
  files fetched when read.
- Merges are by line, on the page; anything beyond that goes to a merge
  request.
- GitLab only for now. GitHub's API has the same calls (trees, blobs, the
  Git Data API for commits) and answers CORS requests, but its OAuth token
  endpoint does not: a GitHub version would need a small token exchange
  of ours, or tokens pasted by the user.

## References

- REST API: repository tree, files and archives
  (https://docs.gitlab.com/api/repositories/), commits with several
  actions (https://docs.gitlab.com/api/commits/#create-a-commit-with-multiple-files-and-actions),
  compare (https://docs.gitlab.com/api/repositories/#compare-branches-tags-or-commits).
- OAuth 2 with PKCE: https://docs.gitlab.com/api/oauth2/
- Token scopes: https://docs.gitlab.com/user/profile/personal_access_tokens/#personal-access-token-scopes
