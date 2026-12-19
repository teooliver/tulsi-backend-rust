---
status: accepted
---

# Workspaces and Shares decide what a User sees

Today every logged-in User sees every Board, Project, Task and Label, and
Users have no roles. Once more than one group of people uses Tulsi, whether
a company, a couple of friends or someone on their own, each group must see
only its own work. We decided (TUL-032):

- **Every piece of data belongs to exactly one Workspace.** That covers
  Projects (and so Tasks and Prefixes), Boards, Labels, Teams and Saved
  Views. Nothing is shared between Workspaces.
- **There is only one kind of Workspace.** A User gets one when their account
  is created, and any User can create more. Whoever creates a Workspace is
  its first Workspace Admin. Personal use is just a Workspace with one
  Member. There's no "personal" type with its own rules.
- **Inside a Workspace, Projects and Boards are private until Shared.** A new
  one is Shared only with the Member who created it. It can be Shared with
  Teams or single Members, and anyone it's Shared with can change who else
  it's Shared with. This is what keeps a one-person Workspace private after
  someone else joins it.
- **A Task is visible when its Project is.** Every Task has exactly one
  Project but may be in no Column, so the Project is the only reliable
  anchor. A Board shows only the Tasks the User can see.
- **Roles manage people, not content.** A Workspace Admin manages Members
  and Teams. A System Admin manages Workspaces and Users across the
  deployment. Neither can see a Project or Board unless it's Shared with
  them. A Workspace Admin can add themselves to a Team, and so can let
  themselves in. That's allowed for now.
- **System Admins are made only from the command line,** by a command run on
  the server. No HTTP endpoint can make one, so nobody can grab a fresh
  deploy.
- **The Workspace goes in the API path:** `/workspaces/{workspace_id}/...`.
  `/auth/*`, `/auth/me`, the list of the User's own Workspaces and System
  Admin routes stay outside it.
- **The API answers 404, not 403,** for a Workspace the User isn't a Member
  of, and for a Project, Board, Column or Task they can't see. So nobody can
  find out that something exists.

None of this is built yet. The build Tickets are listed in TUL-032. Update
this ADR if building them changes a decision.

## Considered Options

- **Company plus a separate personal mode.** Rejected. Two kinds of
  container mean two sets of access rules, and a personal space that can't
  have Members can't share a Board with a friend.
- **Teams over one global space (TUL-001 alone).** Rejected. Labels,
  Prefixes and Users would still be shared across every group, and we'd
  have to rework it when the second company arrives.
- **Workspace Members see everything in the Workspace.** Simpler: no Shares
  inside a Workspace. Rejected, because then inviting a friend to see one
  Board shows them all your work.
- **Task visibility follows its Board.** Rejected. A Task can be in no
  Column, and a Project's Tasks can sit on several Boards, so one Task
  could be both visible and hidden.
- **Workspace in a header or in the access token instead of the path.**
  Rejected. A path is explicit in logs and links, easy to put in cache keys,
  and the generated client can't forget it.
- **System Admins can read everything, for support.** Rejected to keep Tulsi
  as private as possible. A logged "view as support" action could come
  later if we need one.

## Consequences

- Every route except auth moves under `/workspaces/{workspace_id}`, so the web
  client's generated API client changes everywhere.
- One middleware checks Membership for every Workspace route. Repositories
  filter by Workspace and by Share. Every query that lists Tasks, Projects or
  Boards (Saved View Execute, `/users/{id}/tasks`, Column Tasks) has to apply
  the Share rule too.
- Things that are unique across the whole system become unique per
  Workspace: Label names, Prefixes and `task_reference_counters` (ADR 0004;
  `TUL` stays reserved everywhere). Cache keys (ADR 0002) include the
  Workspace.
- **Assignees:** only someone who can see a Task's Project can be its
  Assignee. When a User loses access to a Project, they're removed as the
  Assignee of its Tasks. This is recorded in each Task's History as an
  Assignment change, made by the User whose action caused it.
- **Orphans (temporary):** when the last Member a Project or Board is Shared
  with leaves the Workspace, it's Shared with the Workspace Admins. So
  nothing ends up with nobody able to see it. The build Ticket for Shares
  records the details in its own ADR, and TUL-033 revisits the rule.
- A Workspace can be deleted only while it's empty. Deleting one that isn't
  empty is TUL-033.
- `/users` can no longer list every User in the deployment. A Member sees
  the Members of their Workspaces, and only System Admins see all Users.
