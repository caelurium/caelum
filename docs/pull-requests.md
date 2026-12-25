# Pull requests

Install [GitHub CLI](https://cli.github.com/) and run `gh auth login`.
In your repository folder, run `gh auth status` to check the account and
`gh pr list` to confirm it can read the repository’s pull requests.
Open that folder in Caelum and select **Pull requests** in the sidebar footer, or
search for **Pull requests** in the command palette.

## Discovery and review

**Pull requests** groups open PRs associated with checkout/session branches, including
stack ancestors. Shared URLs appear once. Caelum records branch history during
execution and preserves it across restarts and archive/undo. Concurrent sessions
sharing a checkout do not claim ambiguous branch changes; linked worktrees are
independent.

Discovery also reads the review decision. A conversation shows **PR #… · Changes
requested** for an open PR on its recorded branch or branch history, giving the
current recorded branch priority. Selecting the link opens the same review screen
as the PR list. A pending agent question or approval takes precedence in the title.

Select a PR to preview it. Choose **Review** to open the main review screen,
or select a changed file to jump to its diff. **Session** opens the session
associated with the PR's source branch and restores its conversation and draft,
including sessions in linked worktrees and earlier recorded branches. Among matching
sessions, active sessions take priority, followed by the selected session and recent
activity. If no association is known, **Worktree** opens the checkout instead.
A compact header identifies the reviewed repository and PR,
with its state, title, author, source → destination branches and change counts.
Long titles use at most two lines; hover truncated titles or branches for the full
text. The header keeps Back, GitHub and Refresh available while loading or retrying.

In [**Overview**](design/previews/rune-light-overview.png), read the description
and discussion alongside the merge controls. Checks and merge actions stay in
place as you scroll. In a [narrow pane](design/previews/rune-dark-merge-blocked-small.png)
they sit above the description.

The **Checks** summary names the first failure. Expand it to see
[individual jobs](design/previews/rune-light-check-details.png), with failures
first. Open a job to see its run, or use **Logs** on a failed GitHub Actions
job. **Fix in child session** starts work on that failure. Cancelled runs have
their own count and link. **Refresh review** reloads metadata; open reviews
also refresh every 30 seconds.

Relative links in Markdown open on GitHub at the reviewed revision. Descriptions
can show up to four [inline previews](design/previews/rune-dark-overview-image.png)
from `raw.githubusercontent.com` at that repository and commit. Other images
and images that can't load appear as links.

## Files and feedback

**Files changed** shows one continuous native unified/split diff. The independently
scrollable, searchable file list and previous/next-thread controls navigate within
it; collapse the list when more code space is needed. Further pages load near the end or with
**Load more files**. Large patches remain windowed. Reading position survives
refresh and review-tab navigation. Local and remote diffs keep separate state.
Patch headers offer copy/selection context actions. Binary or GitHub-omitted
patches are marked unavailable and link to GitHub.

Discussions, review summaries, threads and replies retain author, file/line,
resolution/outdated status and available diff context. Current threads appear
inline, resolved threads expand on demand, and unavailable-line/outdated comments
remain accessible. **More** loads additional
pages/replies. Selecting comments reveals the pinned **Address selected comments**
action to submit the source-linked feedback as a new turn to its displayed session.
The destination must be connected and idle with no pending requests or queued messages.
Its independent composer draft and attachments are preserved.

On an open PR, use **Reply** to post directly to a thread, or **Resolve** /
**Unresolve** when GitHub allows it. To batch feedback, click **+** in a diff
line's gutter and choose **Add to review**. Added and removed lines keep their
respective sides of the patch. Open **Review (N)** in the header to inspect or
remove pending comments, add a summary, and submit **Comment**, **Approve**, or
**Request changes**. Requesting changes requires a summary.

Review summaries, queued comments and thread reply drafts stay in memory for
that checkout, PR and revision.
Navigating away, refreshing the same revision or a failed submission keeps the
draft. A changed head or base clears it so an old comment cannot land on a new
line. Cached reviews are read-only until GitHub verifies the revision.

File/feedback reads are pinned to the displayed head and request generation;
late responses cannot replace a different review or mix commits. Periodic metadata
refresh failures retain loaded data and expose a retryable error.

## Branch updates and merging

**Update branch** appears when the branch is behind and requests GitHub's
base-into-head update. Use the dropdown beside **Merge** to choose a merge commit,
squash or rebase. Pending, blocked and conflicting states disable merging; draft,
merged and closed PRs omit the merge action. Both mutations pin the displayed head; GitHub checks
permissions and repository rules. In-flight mutations remain locked across
navigation and refresh, and errors remain available for retry.

Type **#** at the composer caret to attach session-related PR context without
leaving the draft. The [migration record](design/rune-migration.md) tracks the
remaining real-workflow acceptance.
