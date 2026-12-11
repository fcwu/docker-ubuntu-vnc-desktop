## Context

CI publishes to `ghcr.io/${{ github.repository }}`, so the image name follows the GitHub repository name. GitHub redirects web and git URLs of a renamed repository; GHCR does not redirect package names.

## Goals / Non-Goals

**Goals:** 7.0.0 and later publish to `ghcr.io/fcwu/deskduet`; documentation and in-image text use the new name.

**Non-Goals:** renaming `vncd`, environment variables, API paths, the MCP server name or the GNOME extension UUID; changing the Docker Hub image.

## Decisions

- CI sets `IMAGE: ghcr.io/${{ github.repository_owner }}/deskduet` instead of deriving it from the repository. The rename of the repository and the merge of this change can then happen in either order, and a fork publishes under its own owner as before.
- `SOURCE` stays `https://github.com/${{ github.repository }}`: before the repository rename it points at the old URL, which GitHub redirects.
- The GNOME extension UUID keeps `vncd@fcwu.github.io`; it names the program, and changing it would make GNOME treat it as a new extension.
- The MCP server name stays `vncd` and the README keeps `claude mcp add ... desktop`.

## Risks / Trade-offs

- The monthly scheduled release from `main` runs with the code on `main`. Until this change reaches `main` it still publishes 6.0.x to the old name, which is intended.
- The old GHCR package page keeps the description of its last image; it cannot point at the new name without publishing to it again.
