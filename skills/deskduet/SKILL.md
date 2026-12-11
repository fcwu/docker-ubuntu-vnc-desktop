---
name: deskduet
description: Use when an agent needs a Linux desktop with a web browser that a person can watch or take over, when asked to run, start or use DeskDuet (ghcr.io/fcwu/deskduet, formerly docker-ubuntu-vnc-desktop), or when testing a web app in a visible browser inside a container.
---

# DeskDuet for agents

DeskDuet is a Docker image with a Linux desktop. A person watches and uses it in a web browser while the agent drives the same desktop through an HTTP API, an MCP server, and Chromium's DevTools protocol. API details: [README](https://github.com/fcwu/deskduet#agent-api-and-mcp).

## Start the desktop

Rules:

- Set `AGENT_API=true`. Without it every agent endpoint answers 404.
- Publish container port **80** (the web page and every API). `-p 6080:80` serves `http://localhost:6080/`.
- Set `WEB_PASSWORD` to a random value whenever the port is reachable from anything but this machine. Send it as `Authorization: Bearer <password>`, never in a URL. Give it to the person in the chat, since they log in with it.
- Give Chromium shared memory: `--shm-size 2g` or `-v /dev/shm:/dev/shm`.
- Wait until `GET /api/health` answers `success` before the first other call.

```shell
WEB_PASSWORD=$(openssl rand -hex 12)
docker run -d --name desk -p 6080:80 --shm-size 2g \
  -e AGENT_API=true -e WEB_PASSWORD="$WEB_PASSWORD" -e RESOLUTION=1280x800 \
  ghcr.io/fcwu/deskduet
until curl -fsS -H "Authorization: Bearer $WEB_PASSWORD" http://localhost:6080/api/health; do sleep 1; done
```

Suggestions:

- `RESOLUTION`: set a fixed size. Without it the desktop follows the watcher's browser window, and coordinates from an earlier screenshot stop matching after a resize.
- Flavor: the default (`xfce4`) is light and enough for browser work. Use a `-ubuntu-26.04-labwc` or `-gnome` tag only when sound or video matters; those need `-p 8443:8443/udp` too. Tags: [README](https://github.com/fcwu/deskduet#image-tags).
- On Linux, add `--add-host host.docker.internal:host-gateway` to reach servers on the host.
- Bind to `127.0.0.1:6080:80` when only this machine needs the page.

## Connect

```shell
claude mcp add --transport http desktop http://localhost:6080/api/mcp \
  --header "Authorization: Bearer $WEB_PASSWORD"
claude mcp add browser -- npx @playwright/mcp@latest \
  --cdp-endpoint http://localhost:6080/api/browser \
  --cdp-header "Authorization: Bearer $WEB_PASSWORD"
```

The first gives `screenshot`, `click`, `type`, `key`, `list_windows` and friends; the second drives the Chromium window on the desktop, which is open from the start. MCP servers added during a session load in the next one; until then, use `curl`. Without MCP, call the same endpoints with `curl` ([README](https://github.com/fcwu/deskduet#agent-api-and-mcp)).

If `/api/browser/json/version` answers 404 with `AGENT_API=true`, the image predates the Browser API: use `HTTP_PASSWORD` instead of `WEB_PASSWORD` and drive Chromium with screenshots and input.

## Act

Suggestions, in order of preference:

1. **Web pages: Playwright MCP.** It reads the page structure and clicks by element reference, in the window the person sees. No screenshots or coordinates.
2. **Anything a command can do: a shell.** `docker exec -u <USER> desk ...` is faster and more reliable than typing into a terminal on the desktop. The desktop runs as the container's `USER` variable: root (home `/root`) unless set, else `/home/<USER>`. Open a visible terminal only when the person should see the command; on `xfce4`, `key ctrl+alt+t` opens one.
3. **Everything else: screenshots and input.** Take `screenshot` with `max_width` to save tokens; coordinates are always screen pixels, and the full size comes with the image. Type text with `type`, not key by key; it handles Chinese and other non-keyboard text.

After each step that changes the screen, check the result (page snapshot, command output or a new screenshot) before the next one.

## Share with the person

Rules:

- Tell the person the URL and password before you start, and say what you are about to do on screen.
- Do not send input while the person is typing or moving the pointer; ask, then continue.
- When done, `docker stop desk`. Remove the container only when the person agrees: its files go with it.
