# Battle mode: plan

Status: a plan, not built yet. It says what battle mode is, how a game of it goes,
what has to change in the code, and in what order to build it. Decisions still open
are listed at the end.

## In short

Players split into two or more teams. Every team dubs the same clip. Inside a team,
players hand out the roles however they like, and more than one of them can record
the same role. The team then picks its best performer for each role (or, in advanced
mode, its best take for each line) to put up against the other teams. Everyone
watches the teams' versions, line by line or whole clip after whole clip, and the
teams are scored by how well they match the original voices, by a vote among the
players (voting for yourself is allowed), or by a mix of the two. At the end there
is a scoreboard, and then a mashup: every take from the battle is kept, so players
can build one dub out of any takes they like.

## How a battle goes

1. **Setting up** (lobby, host). The host chooses a clip and turns on battle mode,
   then picks:
   - the number of teams (2 to 4). Teams get a name and a colour, which the players
     can change;
   - the scoring: *voice match*, *players' vote*, or *both*, with a slider for how
     much each counts (half and half to start with);
   - the watching: *line by line* or *whole clips*;
   - the picking: *per role* (the default) or *per line* (advanced).
2. **Joining teams.** Players drag themselves into a team, as they drag themselves
   onto roles today. The host can move anyone. Teams don't have to be the same size.
3. **Casting inside each team.** Each team's members drag themselves onto roles.
   Two or more members can take the same role: they will compete within the team.
   A role nobody takes keeps its original voice, and the game warns the team
   before recording starts.
4. **Recording.** As today: each player records the lines of their roles, with the
   lead-in, countdown and score after each take. Players only hear their own takes.
   The host ends recording when everyone is done.
5. **Picking.** Each team on its own screen: for each role, the takes of each member
   who played it, side by side, with their match scores. The team chooses who plays
   the role in the final version (in advanced mode: who plays each line). Members
   vote for a pick on their own screens; the pick with the most votes wins, and a
   tie goes to the take with the better match score. When every role has a pick,
   the team presses "Ready". Roles with one performer need no pick.
6. **Showdown.** Everyone watches together, in step, as watching works today.
   - *Line by line*: for each line (or each scene, see the open questions), the
     clip plays that moment once per team, each with that team's take and a
     banner in the team's colour. Then everyone votes for the best one, if
     votes count. Then on to the next line.
   - *Whole clips*: each team's whole version plays in turn, then everyone votes.
   The order of the teams changes from round to round, so no team always goes first.
7. **Results.** The scoreboard fills in with some ceremony, one team at a time: each
   team's match score, its votes, and the total. Small awards too: the best single
   take by match score, the take with the most votes, the closest call.
8. **Mashup.** Anyone can open the mashup: a list of the clip's lines, each with
   every take recorded for it in the battle (all teams, all members, picked or not)
   plus the original voice. Choose one per line, play it, and save. Quick fills:
   "Each team's picks", "Best match per line", "Vote winners", "Surprise me"
   (random). The mashup is saved as an ordinary dub, so it can be watched again
   and downloaded with all the extras.

Every battle is saved with the clip, like dubs are now. It can be watched again
later, and its takes stay available for new mashups.

## Scoring

A team's score is out of 100.

- **Voice match.** Each take already gets a match score, 0 to 100, when it is
  recorded. A team's match score is the average over the lines of the takes it
  picked, weighted by line length so a long line counts for more than a grunt.
  A line left with its original voice scores 0.
- **Players' vote.** Each player has one vote per round (a line, or the whole clip).
  A team's vote score is its share of the votes, times 100. Voting for your own
  team is allowed. Bigger teams would then get more votes, so each team's voters
  together carry the same weight. For example, with a team of 3 against a team
  of 1, each vote from the team of 3 counts as a third. This balancing is on by
  default and can be turned off.
- **Both.** match × w + votes × (1 − w), where the host chooses w (0.5 to start).

In line-by-line mode each round's winner is also shown as it goes, but the total
decides the battle. Who voted for whom stays hidden; only the counts are shown.

## What changes in the code

The pieces that exist already carry most of it: casting by dragging, recording,
scoring takes, mixing, synced watching, saved dubs and the export. Battle mode needs
four changes to them, then its own part on top.

### Groundwork in what exists

1. **More than one take per line.** A dub keeps one take per line today
   (`Inner::takes`: line id to `TakeMeta`). A battle needs a take per line *per
   performer*. Change the store to key takes by (line, player), and name the files
   with the performer:

   `03 Alice - Did you hear that (Sam) [k3j9x2tq7m-p8d2].flac`

   Normal dubs keep one performer per line, so for them nothing changes but the
   file name. `layout.rs` renames older takes at start, as it already does for
   other changes.
2. **More than one player per role.** `GameState::cast` maps a character to one
   player. Battles need a character to have a list of players, per team. The
   lobby's casting becomes a special case: one team, one player per role.
3. **Mixing from a list of takes.** `media::mix` already takes a list of takes. Pull
   the choosing of those takes out of `game/mix.rs`, so a team's version, a
   mashup and a normal dub are all mixed the same way from "which take for each
   line".
4. **Synced playback of a part of a clip.** Watching plays a whole mix in step.
   Line-by-line rounds need "play from A to B with this mix" for everyone at
   once. That is `Playback` with an end time and a choice of mix.

### Battle mode itself

- **Protocol** (`protocol.rs`):
  - a `battle: Option<BattleState>` in `GameState`, with the teams, the settings,
    the stage, each team's casting and picks, the round being watched, the vote
    counts, and the results;
  - new `ClientMessage`s: `JoinTeam`, `RenameTeam`, `CastInTeam`, `Pick`,
    `TeamReady`, `Vote`, and host messages to move between stages;
  - a phase for each new stage: `Picking`, `Showdown`, `Results`. Recording is
    reused as it is.
- **Host**: a new `game/battle.rs` for the stages, teams, picks, votes and scores.
  It uses `dubs.rs` for storing takes and `mix.rs` for each team's version.
  Battles are saved beside dubs:

  ```
  clips/<clip>/battles/battle-1/
    battle.json        teams, members, settings, picks, votes, results
    takes/             every take recorded in the battle, named as above
    red-team.m4a       each team's version, mixed
  ```

- **Site**: `web/src/pages/battle/`, with
  - `Teams.svelte`: joining teams and casting inside them, in the lobby;
  - `Pick.svelte`: comparing teammates' takes and voting on picks;
  - `Showdown.svelte`: the rounds, with team banners and voting;
  - `Results.svelte`: the scoreboard and awards;
  - `Mashup.svelte`: choosing a take per line from everything recorded.

  Recording reuses `pages/record/` as it is: the player's lines come from their
  roles in their team.

## Order of work

Each step ends with the game working and with the end-to-end test
(`tools/e2e/run.mjs`) extended to cover it. Two browsers make two teams of one; a
third browser would test two members sharing a role.

1. Groundwork 1 to 3 above (no visible change; normal games keep working).
2. Teams and casting in teams, in the lobby.
3. Recording for teams, with shared roles.
4. Picking, per role, then per line.
5. Showdown, whole clips first (it reuses watching), then line by line
   (groundwork 4).
6. Voting and scores; results.
7. Mashup.

## Open questions

1. **Who decides a team's pick**: a vote among the team (planned above), or one
   captain?
2. **Rounds in line by line mode**: one line at a time can drag on in a long clip
   (40 lines × 3 teams). Group lines into rounds by scene cut instead, or let the
   host choose?
3. **Time limits**: should picking and voting have a countdown, or wait for
   everyone?
4. **What everyone sees during picking**: only their own team's takes (planned),
   or should every team see the others' work in progress?
5. **Late joiners**: can a player join a team after recording has started? (Planned:
   yes, the host can add them, and they record what they can.)
