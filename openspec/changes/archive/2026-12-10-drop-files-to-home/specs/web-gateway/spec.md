## ADDED Requirements

### Requirement: File upload API
`POST /api/upload?name=N` SHALL store the request body as a file in the desktop user's home directory and return `{"code":200,"data":{"name":S}}`, where `S` is the stored file name. When a file named `N` exists, the gateway SHALL store the body under the first free name of the form `stem (k).ext` (k = 1, 2, ...) and SHALL never overwrite an existing file. The file SHALL appear under its final name only after the whole body was received, owned by the desktop user with mode 0644. The request SHALL be refused with 400 when `N` is missing, empty, `.` or `..`, contains `/` or NUL, or is longer than 255 bytes; with 415 when `Content-Type` is not `application/octet-stream`; and with 403 when a `Sec-Fetch-Site` header is present and is neither `same-origin` nor `none`. The body size SHALL not be limited by the gateway. The endpoint SHALL be subject to `HTTP_PASSWORD` and `RELATIVE_URL_ROOT` like the other API paths.

#### Scenario: Upload into the home directory
- **WHEN** `USER=doro` and a client posts `hello` with `name=notes.txt`
- **THEN** `/home/doro/notes.txt` contains `hello`, is owned by `doro`, and the response names `notes.txt`

#### Scenario: Name taken
- **WHEN** `/home/doro/notes.txt` exists and a client posts with `name=notes.txt`
- **THEN** the body is stored as `/home/doro/notes (1).txt` and `notes.txt` is unchanged

#### Scenario: Path in the name
- **WHEN** a client posts with `name=../etc/passwd`
- **THEN** the response is 400 and no file is written

#### Scenario: Cross-site form
- **WHEN** a page on another site posts a form to `/api/upload`
- **THEN** the response is 415 or 403 and no file is written

### Requirement: Web client file drop
Dropping files from the local file manager onto the VNC view SHALL upload each file to `/api/upload`, one after another. While files are dragged over the view, the client SHALL show an overlay saying the files go to the home directory. During an upload the noVNC status bar SHALL show the file name and the percentage; afterwards it SHALL show the stored names or the error. Folders in a drop SHALL be skipped with a message naming them.

#### Scenario: Drop from Finder
- **WHEN** the user drags `report.pdf` from Finder onto the desktop in the browser
- **THEN** `report.pdf` appears in the desktop user's home directory and the status bar says it was saved there
