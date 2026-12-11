## Why

An agent told to "use a DeskDuet desktop" has to guess how: in a baseline test without guidance, agents left out `AGENT_API=true` (so every API call answers 404), guessed the MCP path and the port mapping, did not know the password variable, polled `/` instead of the health check, drove Chromium through screenshots and keys although `/api/browser` exists, and left the screen size free, so coordinates moved when the person resized the browser window (issue #343).

## What Changes

- New `skills/deskduet/SKILL.md`, an Agent Skill: starting a container for an agent and a watching person, waiting for it, connecting the desktop MCP server and Playwright MCP, choosing between the browser API, a shell and pixels, and sharing the desktop with the person.
- Results the agent must reach are rules; tactics are suggestions with their reason.
- The skill links the README for the API details instead of repeating them.
- The README links the skill from the agent API section.

## Capabilities

### New Capabilities

- `agent-skill`: the Agent Skill shipped in the repository.

### Modified Capabilities

None.

## Impact

- `skills/deskduet/SKILL.md` (new).
- `README.md`, `README.zh-TW.md`: a pointer to the skill.
- Stacked on `browser-api` (PR #347): the skill tells agents to use `/api/browser`.
