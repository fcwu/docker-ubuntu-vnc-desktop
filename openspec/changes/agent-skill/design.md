## Context

Two baseline runs (Sonnet, no skill, no web access) planned a DeskDuet task from scratch. Both missed `AGENT_API=true`; one mapped `6080:6080`, one used the MCP path `/mcp`; neither knew `WEB_PASSWORD` or `/api/browser`; both waited on `/` or the logs; both read the web page from screenshots. One bound everything to localhost and asked for an SSH tunnel although the user asked for LAN access.

## Goals / Non-Goals

**Goals:**
- An agent with only the skill gets a working, password-protected desktop and the right connection on the first try.
- The skill stays short enough to load whole; details live in the README.

**Non-Goals:**
- Installing the skill into a user's agent (`~/.claude/skills`) automatically.
- Covering the accessibility tree (decided against in #343).

## Decisions

### Location and name
`skills/deskduet/SKILL.md`, as the issue proposed, so it can be copied or linked into an agent's skills directory as one folder.

### Rules versus suggestions
Rules: the `docker run` essentials (`AGENT_API`, `WEB_PASSWORD` when the port is reachable beyond the machine, container port 80, shared memory), waiting for health, Bearer authentication, telling the person the URL and password, not typing while the person types, and stopping rather than removing the container. Suggestions with reasons: flavor choice, fixed `RESOLUTION`, Browser API before pixels, shell for command-line work, scaled screenshots, checking after each step.

### No timing values
The skill says what to wait for (health status), not how long, so the numbers live in the image's health check.

### Version check instead of a version number
Older images lack `/api/browser` and `WEB_PASSWORD`. The skill tells the agent to check `/api/browser/json/version` and fall back to `HTTP_PASSWORD` and screenshots, instead of naming a release that does not exist yet.

## Risks / Trade-offs

- [The skill drifts from the README] → It links README sections for every endpoint and repeats only what an agent needs to start.

## Migration Plan

Documentation only.

## Open Questions

None.
