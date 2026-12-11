## 1. Image and CI

- [x] 1.1 `.github/workflows/ci.yml`: `IMAGE` is `ghcr.io/${{ github.repository_owner }}/deskduet` in every job; `DESCRIPTION` names DeskDuet
- [x] 1.2 `Dockerfile` OCI labels, `Makefile` default `REPO`
- [x] 1.3 `frontend/index.html` title, `vncd/Cargo.toml` description, `vncd/src/main.rs` doc comment, `vncd/src/config.rs` help URL
- [x] 1.4 `rootfs/` comments and the GNOME extension description and URL

## 2. Docs

- [x] 2.1 README.md: title, tagline, description, image names, note on the old name
- [x] 2.2 README.zh-TW.md: same as 2.1
- [x] 2.3 DEVELOPMENT.md and ARCHITECTURE.md mention of the name, if any

## 3. Verify

- [x] 3.1 No reference to `docker-ubuntu-vnc-desktop` remains outside the old-name note and archived changes
- [x] 3.2 `make test`, `make lint`, image build and start of one image
- [x] 3.3 `openspec validate rename-deskduet --strict`
