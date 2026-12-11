# DeskDuet

[English](README.md) | 繁體中文

[![ci](https://github.com/fcwu/deskduet/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/fcwu/deskduet/actions/workflows/ci.yml)

*A desktop for humans and AI, in harmony.*

DeskDuet 是一個 Docker image，提供 Ubuntu 或 Debian 桌面：人在瀏覽器裡操作，AI agent 同時透過 HTTP API 或 MCP 操作同一個桌面，agent 要先設 `AGENT_API=true`。桌面有 Xfce、Ubuntu 外觀的 GNOME，或 Wayland 上的 labwc。

DeskDuet 到 6.x 為止叫 `docker-ubuntu-vnc-desktop`。那些 image 留在 `ghcr.io/fcwu/docker-ubuntu-vnc-desktop`，不再更新；請改用 `ghcr.io/fcwu/deskduet`。

容器的 entrypoint 是一支 Rust 程式 `vncd`。它啟動 VNC server 和桌面並維持運作，同時提供瀏覽器用戶端、VNC WebSocket 橋接和一組小型 HTTP API。細節見 [ARCHITECTURE.md](ARCHITECTURE.md)。

- [快速開始](#快速開始)
- [功能](#功能)
- [環境變數](#環境變數)
- [Wayland 桌面的影音](#wayland-桌面的影音)
- [放在 reverse proxy 後面](#放在-reverse-proxy-後面)
- [額外程式](#額外程式)
- [Agent API 與 MCP](#agent-api-與-mcp)
- [疑難排解](#疑難排解)
- [授權](#授權)

## 快速開始

啟動容器，開 `6080` port：

```shell
docker run -p 6080:80 -v /dev/shm:/dev/shm ghcr.io/fcwu/deskduet
```

瀏覽 http://127.0.0.1:6080/

<img src="screenshots/ubuntu-26.04-xfce4.jpg" width=700/>

工具列浮在頁面頂端中央，滑鼠離開兩秒後會收起，只留一個小把手；滑鼠碰到把手才會再出現，按圖釘可以讓它一直顯示。工具列上有兩個設定要注意：

- **聲音預設關閉。** `labwc` 和 Ubuntu 26.04 的 `gnome` 要按橘色的喇叭按鈕才聽得到桌面的聲音；每次打開頁面都會從靜音開始。按鈕在 WebRTC 畫面開始播放後才出現。其他 image 沒有聲音。
- **桌面大小跟著瀏覽器視窗。** 想固定大小，到設定（齒輪）關掉 **Resize desktop with window**；瀏覽器會記住這個選擇。

### Image tag

Image 發佈在 `ghcr.io/fcwu/deskduet`，支援 `linux/amd64` 和 `linux/arm64`。每個 release 發佈 `<version>-<base>-<flavor>` 格式的 tag；`<version>` 和 `latest` 指向最新 release 的 `<version>-ubuntu-26.04-xfce4`。

| Base | Tag |
|------|-----|
| Ubuntu 26.04 | `<version>-ubuntu-26.04-xfce4`、`<version>-ubuntu-26.04-gnome`、`<version>-ubuntu-26.04-labwc` |
| Ubuntu 24.04 | `<version>-ubuntu-24.04-xfce4`、`<version>-ubuntu-24.04-gnome` |
| Debian 13 | `<version>-debian-13-xfce4`、`<version>-debian-13-gnome` |

除了 `latest`，每個 tag 都以 release 版本開頭，例如 `7.0.0-ubuntu-26.04-xfce4`。要自己 build，見 [DEVELOPMENT.md](DEVELOPMENT.md#build-and-run)。

依需求挑 flavor：

| Flavor | 桌面 | 顯示 | 影音 | 閒置記憶體 |
|--------|------|------|------|-----------|
| `xfce4` | Xfce | X11 | 無 | 約 130 MiB |
| 24.04 與 Debian 13 的 `gnome` | GNOME Shell | X11 | 無 | 約 460 MiB |
| `labwc` | labwc 加 waybar，輕量 | Wayland | 有，走 WebRTC | 約 80 MiB |
| 26.04 的 `gnome` | Ubuntu Desktop（GNOME Shell 50） | Wayland | 有，走 WebRTC | 約 950 MiB |

記憶體在 arm64 上量測。Ubuntu 上的 `gnome` 跟剛裝好的 Ubuntu Desktop 長得一樣：Yaru 主題、Ubuntu 桌布和 dock。容器裡沒有 systemd 和 logind，所以沒有電源管理和螢幕鎖定。

<img src="screenshots/ubuntu-24.04-gnome.jpg" width=700/>

## 功能

- **影音**：用 `labwc` 或 Ubuntu 26.04 的 `gnome`，桌面畫面和聲音透過 WebRTC 送到瀏覽器。聲音預設關閉，每次載入頁面後要按工具列的喇叭按鈕。見 [Wayland 桌面的影音](#wayland-桌面的影音)。X11 image 只有 VNC 畫面。
- **Agent API 與 MCP**：給 AI agent 截圖、操作滑鼠鍵盤、列出視窗；見 [Agent API 與 MCP](#agent-api-與-mcp)。
- **桌面大小跟著瀏覽器視窗。** 停止調整視窗半秒後，桌面換成新的大小；開著的視窗會保留，連線不中斷。想固定大小，在工具列的設定關掉 **Resize desktop with window**，之後用 **Fit desktop to window** 按鈕或打開 `/resize` 手動調整一次。多個瀏覽器同時看同一個容器且都開著這個設定時，最後調整視窗的那個決定桌面大小。設了 `RESOLUTION=1920x1080` 就固定大小，設定和按鈕都會停用。
- **拖檔案進桌面**：從檔案管理員拖到瀏覽器裡的桌面上，檔案會存到桌面使用者的家目錄；同名檔案存成 `name (1).ext`，狀態列會顯示進度。Script 也能上傳：`curl -H 'Content-Type: application/octet-stream' --data-binary @report.pdf 'http://127.0.0.1:6080/api/upload?name=report.pdf'`。
- **輸入中文、日文、韓文**：直接用你電腦上的輸入法，候選字視窗出現在游標旁邊，選好的字送進桌面上有焦點的視窗。桌面不需要裝輸入法。
- **剪貼簿**雙向同步，支援所有 Unicode 文字。自動同步需要 HTTPS 或 `http://localhost`，其他情況用工具列的剪貼簿按鈕。
- **Chromium** 每個 image 都有。Ubuntu 自己的 `chromium` 套件會裝 snap，容器裡跑不起來，所以 Ubuntu image 改用 [xtradeb PPA](https://launchpad.net/~xtradeb/+archive/ubuntu/apps) 的 deb。
- **HTTPS 與子路徑**：透過 reverse proxy；見 [放在 reverse proxy 後面](#放在-reverse-proxy-後面)。
- **額外程式**跟著桌面啟動、結束後自動重啟；見 [額外程式](#額外程式)。

## 環境變數

不設任何變數就能用。密碼、非 root 使用者、固定解析度等選項都用環境變數設定：用 `-e` 傳入，可以任意組合。

```shell
docker run -p 6080:80 \
  -e USER=doro -e PASSWORD=secret \
  -e WEB_PASSWORD=webpass -e RESOLUTION=1920x1080 \
  -v /dev/shm:/dev/shm ghcr.io/fcwu/deskduet
```

| 變數 | 預設 | 說明 |
|------|------|------|
| `USER` | `root` | 桌面使用者，第一次啟動時建立並給 `sudo` 權限；桌面以這個使用者執行 |
| `PASSWORD` | `ubuntu` | `USER` 的密碼（root 不使用） |
| `WEB_PASSWORD` | | 網頁用戶端與 HTTP API 的密碼，見[密碼](#密碼) |
| `HTTP_PASSWORD` | | `WEB_PASSWORD` 的舊名稱，仍然有效；兩個都設時用 `WEB_PASSWORD` |
| `VNC_PASSWORD` | | 只給連 5900 port 的 VNC viewer 用，見[密碼](#密碼) |
| `RESOLUTION` | 跟著瀏覽器視窗 | 固定解析度，例如 `1920x1080`；見 [功能](#功能) |
| `HTTP_PORT` | `80` | 容器內網頁用戶端的 port |
| `RELATIVE_URL_ROOT` | | 同時在 `/<prefix>/` 下提供服務；見 [子路徑](#子路徑) |
| `LANG` | `C.UTF-8` | 桌面的 locale；image 裡有的 UTF-8 locale 都可以設 |
| `XVNC_ARGS` | | 額外的 [Xvnc](https://tigervnc.org/doc/Xvnc.html) 參數，例如 `-ZlibLevel 1`；Wayland 上會忽略並印出警告 |
| `AGENT_API` | `false` | 設 `true` 開啟給 AI agent 用的截圖、輸入、MCP endpoint 和 Chromium 的 DevTools protocol；見 [Agent API 與 MCP](#agent-api-與-mcp) |
| `WEBRTC_PORT` | `8443` | 僅 Wayland：WebRTC 串流的 UDP port；用 `-p 8443:8443/udp` 開出來 |
| `WEBRTC_HOST` | 頁面網址的 host | 僅 Wayland：瀏覽器送 WebRTC 串流的目標位址；見 [Wayland 桌面的影音](#wayland-桌面的影音) |
| `VNCD_LOG` | `info` | `vncd` 的 log filter，例如 `debug` |

`PASSWORD`、`VNC_PASSWORD`、`WEB_PASSWORD`、`HTTP_PASSWORD` 會從桌面所有程序的環境變數中移除。

### 密碼

`WEB_PASSWORD` 保護網頁、VNC WebSocket 和所有 `/api/` 路徑。瀏覽器會先看到 DeskDuet 登入頁，輸入密碼後直接進桌面，不會再問其他密碼。登入狀態在以下情況結束：7 天沒使用、在工具列設定裡按「Log out」、容器重啟。

- 腳本和 agent 直接帶密碼：`Authorization: Bearer <password>`。HTTP basic authentication 也可以，使用者名稱隨便填，例如 `curl -u x:<password>`。
- 密碼錯誤時，回應會等 1 秒。同一個位址 15 分鐘內錯 10 次，之後會收到 `429 Too Many Requests`，直到這 15 分鐘過完。放在 reverse proxy 後面時，所有用戶端的位址都是 proxy，一個人亂試會讓其他人一起被擋 15 分鐘。
- 沒設 `WEB_PASSWORD` 時，連得到這個 port 的人都能用桌面，`vncd` 啟動時會在 log 警告。

`VNC_PASSWORD` 只給連 5900 port 的 VNC viewer 用，沒加 `-p 5900:5900` 就不會開出去。VNC 認證只用前 8 個字元，加密是老舊的 DES，所以 5900 port 不要對外開，或只綁 localhost（`-p 127.0.0.1:5900:5900`）再透過 SSH 連。網頁用戶端不會問 `VNC_PASSWORD`，由 `vncd` 自己登入 VNC server。

## Wayland 桌面的影音

`labwc` 和 Ubuntu 26.04 的 `gnome` 透過 WebRTC 把桌面以 H.264 影像加 Opus 聲音送到瀏覽器，host 不需要音效裝置或 kernel module。鍵盤滑鼠仍走 VNC。除了網頁 port 也要開 WebRTC 的 UDP port，打開頁面後按工具列的喇叭按鈕開聲音：

```shell
docker run -p 6080:80 -p 8443:8443/udp ghcr.io/fcwu/deskduet:<version>-ubuntu-26.04-labwc
```

`labwc` 是輕量的選擇：[labwc](https://labwc.github.io) compositor 加 waybar 面板、foot 終端機和 Chromium，閒置約 80 MiB。26.04 的 `gnome` 是完整的 Ubuntu Desktop（GNOME Shell 50），因為 GNOME Shell 用軟體繪圖，閒置約 950 MiB。

<img src="screenshots/ubuntu-26.04-labwc.jpg" width=700/>

- 所有觀看者共用一個 UDP port `8443`；要換 port，設 `WEBRTC_PORT` 並開那個 port。瀏覽器 5 秒內連不到時，頁面改顯示 VNC 畫面。加上 `?webrtc=0` 只用 VNC。
- Reverse proxy 不轉送 UDP，放在 proxy 後面時把 `WEBRTC_HOST` 設成瀏覽器連得到的 Docker host 位址。沒有 TURN server。
- `labwc` 設了 `VNC_PASSWORD` 時，連 5900 port 的 VNC viewer 也會要使用者名稱：就是桌面使用者，沒設 `USER` 時是 `root`。viewer 必須支援 Apple Remote Desktop 認證。26.04 的 `gnome` 只認 `VNC_PASSWORD` 的前 8 個字元。
- `labwc` 的 `/api/windows` 不提供視窗位置和大小，因為 Wayland 不讓其他程式知道視窗在哪。
- GNOME 的檔案管理員（Files）不能以 root 執行：要用就設 `USER`。

## 放在 reverse proxy 後面

容器只提供 HTTP。要 HTTPS，就在前面放一個終結 TLS 的 reverse proxy，把所有請求轉到 HTTP port，包含 WebSocket upgrade（`/websockify` 和 `/api/clipboard`）。

瀏覽器的剪貼簿自動同步需要 HTTPS 或 `http://localhost`，遠端使用者應該透過 TLS proxy 連線。

**Caddy** 會自己申請和更新憑證，預設就轉送 WebSocket upgrade。桌面容器可用 `desktop:80` 連到時的 `Caddyfile`：

```
desktop.example.com {
	reverse_proxy desktop:80
}
```

本機測試時，site address 用 `localhost` 並加上 `tls internal`，就會拿到自簽憑證。

![透過 Caddy 以 HTTPS 連線的桌面](screenshots/reverse-proxy-caddy-https.jpg)

**nginx** 要明確轉送 upgrade header，並給閒置的 VNC 和 `/api/state` 連線長 timeout：

```nginx
map $http_upgrade $connection_upgrade {
    default upgrade;
    ''      close;
}

server {
    listen 443 ssl;
    server_name desktop.example.com;
    ssl_certificate     /etc/nginx/ssl/desktop.crt;
    ssl_certificate_key /etc/nginx/ssl/desktop.key;

    location / {
        proxy_pass http://127.0.0.1:6080;
        proxy_http_version 1.1;
        proxy_set_header Upgrade $http_upgrade;
        proxy_set_header Connection $connection_upgrade;
        proxy_set_header Host $host;
        proxy_read_timeout 1d;
        proxy_buffering off;
    }
}
```

**Cloudflare Tunnel**（`cloudflared`）不需要憑證也不用開 port：把 public hostname 指到容器的 HTTP 服務，例如 `http://desktop:80`。WebSocket 不用額外設定。用 Cloudflare Access 或 `WEB_PASSWORD` 保護這個 hostname，否則任何拿到網址的人都能用這個桌面。

### 子路徑

要在 `https://example.com/desk/` 這種子路徑下提供桌面，把 `RELATIVE_URL_ROOT` 設成不含前後斜線的路徑，proxy 原封不動轉送 `/desk/`，不要拿掉前綴：

```shell
docker run -p 6080:80 -e RELATIVE_URL_ROOT=desk ghcr.io/fcwu/deskduet
```

之後 `http://127.0.0.1:6080/desk/` 和根路徑都能開桌面。

## 額外程式

`/etc/supervisor/conf.d/*.conf` 裡的 `[program:<name>]` 區段會在桌面啟動後執行，結束後自動重啟。支援的 key：`command`、`user`、`directory`、`environment`、`priority`、`autostart`。這些程式會拿到 `DISPLAY=:1`；Wayland 上改拿 `WAYLAND_DISPLAY` 和 Xwayland 的 `DISPLAY=:0`，GNOME on Wayland 還有 `XAUTHORITY`。

```ini
[program:clock]
command=/usr/bin/xclock
user=doro
```

```shell
docker run -p 6080:80 -e USER=doro -v ${PWD}/clock.conf:/etc/supervisor/conf.d/clock.conf ghcr.io/fcwu/deskduet
```

只想在桌面啟動時跑一次的指令，放一個 `.desktop` 檔到桌面使用者的 `~/.config/autostart`。

## Agent API 與 MCP

設 `AGENT_API=true` 後，容器就是給 AI agent 用的桌面：可以透過 HTTP 或 [MCP](https://modelcontextprotocol.io) 截圖、點擊、打字、列出視窗，不需要 VNC client，image 裡也不用 `xdotool`。支援 [Agent Skills](https://docs.claude.com/en/docs/agents-and-tools/agent-skills/overview) 的 agent 可以載入 [skills/deskduet](skills/deskduet/SKILL.md)，裡面寫了怎麼啟動、連線和跟人共用桌面。用 [skills](https://github.com/vercel-labs/skills) CLI 安裝：

```shell
npx skills add fcwu/deskduet --skill deskduet
```

```shell
docker run -p 6080:80 -e AGENT_API=true -e WEB_PASSWORD=secret \
  -v /dev/shm:/dev/shm ghcr.io/fcwu/deskduet
```

加到 Claude Code 當 MCP server：

```shell
claude mcp add --transport http desktop http://localhost:6080/api/mcp \
  --header "Authorization: Bearer secret"
```

然後直接用一般的話問 Claude，例如：

- 「截一張桌面的圖，告訴我開了什麼。」
- 「開終端機，執行 `uname -a` 和 `df -h /`，告訴我結果。」
- 「開 Chromium 到 https://example.com，捲到最下面，告訴我連結文字。」
- 「把 Chromium 視窗拖到螢幕右下角。」
- 「在 Chromium 開 http://host.docker.internal:3000，用測試帳號註冊，告訴我有沒有哪頁壞掉。」（`host.docker.internal` 是 Docker host；Linux 上 `docker run` 要加 `--add-host host.docker.internal:host-gateway`。）

MCP 工具有 `screenshot`、`click`、`move`、`drag`、`scroll`、`key`、`type`、`list_windows`。同樣的操作用 HTTP：

```shell
curl -H 'Authorization: Bearer secret' -o screen.png 'http://localhost:6080/api/screenshot?max_width=1280'
curl -H 'Authorization: Bearer secret' -H 'Content-Type: application/json' http://localhost:6080/api/input -d '{"actions": [
  {"type": "click", "x": 640, "y": 400},
  {"type": "type", "text": "中文 hello"},
  {"type": "key", "keys": "ctrl+s"}
]}'
curl -H 'Authorization: Bearer secret' http://localhost:6080/api/windows
```

- 座標是螢幕像素。縮小的截圖會在 `X-Screen-Width`/`X-Screen-Height`（HTTP）或文字內容（MCP）附上實際大小。
- 動作：`move`、`click`（`button`、`count`）、`down`/`up`、`drag`（`from`、`to`）、`scroll`（`dx`、`dy`，單位是滾輪格數）、`key`（xdotool 名稱，例如 `Return`、`ctrl+shift+t`、`super`）、`type`（任何 UTF-8 文字）、`wait`（`ms`）。整個請求先檢查過才會執行。
- Agent API 操作桌面的權限跟 VNC viewer 一樣。只要其他機器連得到這個 port，或你會用同一個瀏覽器逛其他網站，就要設 `WEB_PASSWORD`。來自其他網站的請求會被拒絕。

### Browser API

設 `AGENT_API=true` 後，桌面上的 Chromium 也會開放 [Chrome DevTools Protocol](https://chromedevtools.github.io/devtools-protocol/)（CDP），透過 web port 的 `/api/browser` 連線。Playwright 這類瀏覽器工具就能用網頁結構和元素參照操作，不用靠像素，操作的也是使用者正在看的那個視窗。

在桌面自己的 MCP server 之外，再加上 [Playwright MCP](https://github.com/microsoft/playwright-mcp)：

```shell
claude mcp add browser -- npx @playwright/mcp@latest \
  --cdp-endpoint http://localhost:6080/api/browser \
  --cdp-header "Authorization: Bearer secret"
```

也可以在 Playwright 程式裡連：

```js
const browser = await chromium.connectOverCDP('http://localhost:6080/api/browser', {
  headers: { Authorization: 'Bearer secret' },
});
```

- Chromium 沒開時，第一個請求會在桌面上把它開起來。如果已經開著一個用別的方式啟動的 Chromium，請求會回 503，把它關掉再試一次。
- Chromium 只在容器內的 127.0.0.1:9222 監聽，agent 透過 web port 加上網頁密碼連進來。
- CDP 能控制整個瀏覽器，包括這個 profile 的 cookie 和已儲存的密碼。

## 疑難排解

1. Chromium crash：給容器更多共享記憶體，`-v /dev/shm:/dev/shm` 或 `--shm-size 2g`，見 https://github.com/fcwu/deskduet/issues/112
2. `docker pull` 回 `manifest unknown`：tag 前面加 release 版本，例如 `7.0.0-ubuntu-26.04-xfce4`。
3. 登入時自動執行程式：放 `.desktop` 檔到桌面使用者的 `~/.config/autostart`，或用 [額外程式](#額外程式)。

## 授權

見 LICENSE 檔。
