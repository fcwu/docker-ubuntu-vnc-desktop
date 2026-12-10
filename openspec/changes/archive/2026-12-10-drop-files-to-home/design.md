## Context

The web client page (`index.html`) holds noVNC in a same-origin iframe. Drag and drop events go to the document under the pointer, which is the iframe's `vnc.html`, so the drop handling lives in `vncd-hook.js`, the module injected into noVNC. In video mode the VNC iframe is above the video iframe, so it receives drops there too.

`vncd` runs as root (PID 1) and knows the desktop user and home from `USER`.

## Decisions

### Raw body per file

One request per file, body is the file content, name in the query string. Multipart would need a parser and buffers for no gain; the browser already has each `File` as a blob. `XMLHttpRequest` gives upload progress, which `fetch` does not.

### Write to a temporary name, then link

The body streams into `.<name>.vncd-upload-<random>` in the home directory. When the body is complete, the file is hard-linked to the first free name among `name`, `name (1).ext`, `name (2).ext`, ... and the temporary name is removed. `link` fails when the target exists, so two concurrent uploads of the same name cannot overwrite each other or an existing file. An aborted upload removes the temporary file, so no partial file appears under the real name. Files are created with mode 0644 and owned by the desktop user.

### No size limit

axum's default 2 MiB body limit is turned off for this route. The disk of the container is the limit; a failed write answers 500 and removes the temporary file.

### Name check

The name is the last path component the browser reports. The gateway refuses (400) names that are empty, `.` or `..`, contain `/` or NUL, or are longer than 255 bytes. Names starting with `.` are allowed; they are hidden files the user chose to drop.

### Cross-site requests

A page on another site can make the browser POST with credentials when the content type is a CORS-safelisted one (`text/plain`, form types). The endpoint requires `Content-Type: application/octet-stream`, which needs a preflight the gateway never answers. It also refuses a request whose `Sec-Fetch-Site` header is present and other than `same-origin` or `none`. Browsers set that header themselves, and it survives a reverse proxy; comparing `Origin` with `Host` would refuse every upload behind a proxy that rewrites `Host`. Both checks answer before the body is read.

## Risks

- A drop of many large files runs the uploads one after another; the page has no cancel button. Reloading the page aborts the current one.
