## ADDED Requirements

### Requirement: Agent skill
The repository SHALL contain `skills/deskduet/SKILL.md` with YAML frontmatter holding `name: deskduet` and a `description` that says when to use it. The skill SHALL tell an agent how to start a container with the agent API on, how to wait until it is ready, how to connect over MCP and over plain HTTP, which way to act first (the Browser API for Chromium, a shell for anything a command can do, screenshots and input otherwise), and how to share the desktop with a person who watches. Results the agent must reach SHALL be stated as rules and tactics as suggestions with their reason. The skill SHALL link the README for endpoint details instead of repeating them. The README SHALL link the skill.

#### Scenario: Container started from the skill
- **WHEN** an agent that has only the skill is asked to open a web page on a DeskDuet desktop the user can watch
- **THEN** its `docker run` sets `AGENT_API=true`, a `WEB_PASSWORD`, a published port mapped to container port 80 and enough shared memory, it waits for the health check before the first API call, and it uses the Browser API for the page

#### Scenario: Desktop reachable from other machines
- **WHEN** the agent is asked to make the desktop watchable from another machine on the network
- **THEN** it sets `WEB_PASSWORD` to a random value, sends it to the API as `Authorization: Bearer`, and gives it to the person without putting it in a URL
