## 1. Text input API

- [x] 1.1 Add a guard for `/api/type` without the `AGENT_API` switch that refuses `Sec-Fetch-Site` other than `same-origin`/`none` and non-JSON bodies, like `/api/upload`; verify the existing agent guard tests still pass with `make test`
- [x] 1.2 Add `POST /api/type` that types `{"text"}` with `Step::Text` and `Agent::run`, limited to 4096 characters; verify with web tests using the fake agent for 200 with `AGENT_API` off, 400 for bad JSON, missing `text` and 4097 characters, 403 for `Sec-Fetch-Site: cross-site` and `same-site`, 200 when `Origin` differs from `Host` behind a proxy, 415 for a non-JSON body and 401 without credentials
- [x] 1.3 Run `make lint` and verify it reports no warnings

## 2. Web client bridge

- [x] 2.1 Add the text field and retarget `rfb._keyboard` to it in `vncd-hook.js`, skipping touch devices and falling back when the private fields are missing; verify in the browser that `ls -la` and Return with ABC reach a desktop terminal and Ctrl+C interrupts a running command
- [x] 2.2 Pass composing keys to the browser, collect committed text from the field and send it to `/api/type` one request at a time; verify in Chrome that the Cangjie keys A, J and Space type `早` in a desktop editor
- [x] 2.3 Queue RFB key events while a request is in flight; verify that committing `中` and pressing Space at once gives `中 `
- [x] 2.4 Show the composition at the last pointer position and hide the field afterwards; verify with a screenshot during a composition
- [x] 2.5 Send nothing in view-only mode; verify that a commit in view-only mode makes no request in the network log

## 3. End to end and docs

- [x] 3.1 Build the xfce4 image and type 200 distinct CJK characters through `/api/type`; verify the editor shows all of them in order and the Xvnc log has no `Failure adding new keysym`
- [x] 3.2 Verify the Cangjie scenario in Safari and Firefox on macOS
- [x] 3.3 Document `/api/type` in the ARCHITECTURE API table and typing with the browser's input method in the README; verify the README renders on the branch page
