## 1. vncd

- [x] 1.1 `upload.rs`: name check, free-name choice and streaming save, with unit tests
- [x] 1.2 `web.rs`: `POST /api/upload` with content type and origin checks, no body limit, chown to the desktop user; route tests

## 2. Web client

- [x] 2.1 `vncd-hook.js`: drag overlay, upload each dropped file with progress in the noVNC status bar, skip folders

## 3. Docs and checks

- [x] 3.1 README section and ARCHITECTURE API table
- [x] 3.2 `make test` and `make lint`
- [x] 3.3 Build the image, drop a file in a browser and check it in the home directory
