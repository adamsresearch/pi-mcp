use axum::extract::{Path, State};
use axum::response::Redirect;
use maud::{html, Markup, PreEscaped, DOCTYPE};

use crate::auth::{UiAdminUser, UiUser};
use crate::models::{DeviceDto, DeviceState, DiscoveredDeviceDto};
use crate::state::AppState;

// ── Pages ──────────────────────────────────────────────────────────────────

pub async fn login_page() -> Markup {
    layout(
        "Login — Remote Pi",
        html! {},
        html! {
            section class="login-shell" {
                div class="login-box" {
                    h1 { "remote-pi" }
                    form id="login-form" {
                        div class="field" {
                            label for="username" { "user" }
                            input type="text" name="username" id="username" autofocus;
                        }
                        div class="field" {
                            label for="password" { "pass" }
                            input type="password" name="password" id="password";
                        }
                        button type="submit" { "login" }
                    }
                    pre id="login-status" {}
                    (inline_script(
                        "document.getElementById('login-form').addEventListener('submit',async e=>{\
                            e.preventDefault();\
                            const f=new FormData(e.target);\
                            const r=await fetch('/api/login',{method:'POST',headers:{'Content-Type':'application/json'},\
                            body:JSON.stringify({username:f.get('username'),password:f.get('password')})});\
                            if(r.ok){window.location='/';return}\
                            const j=await r.json();\
                            document.getElementById('login-status').textContent=j.error||'login failed';\
                        });"
                    ))
                }
            }
        },
    )
}

pub async fn root(UiUser(user): UiUser, State(state): State<AppState>) -> Result<Markup, Redirect> {
    let reconcile = state
        .reconcile()
        .await
        .map_err(|_| Redirect::to("/login"))?;
    let reservations = state
        .list_reservations()
        .await
        .map_err(|_| Redirect::to("/login"))?;

    let n_registered = reconcile.devices.len();
    let n_online = reconcile
        .devices
        .iter()
        .filter(|d| d.state == DeviceState::Online || d.state == DeviceState::Reserved)
        .count();
    let n_reserved = reconcile
        .devices
        .iter()
        .filter(|d| d.state == DeviceState::Reserved)
        .count();

    let my_reservations: Vec<_> = reservations
        .iter()
        .filter(|r| r.user_id == user.id)
        .collect();

    Ok(layout(
        "Dashboard — Remote Pi",
        nav(&user.username, user.is_admin),
        html! {
            section class="stats" {
                h2 { "System" }
                table {
                    tbody {
                        tr { td { "Registered" } td class="num" { (n_registered) } }
                        tr { td { "Online" } td class="num" { (n_online) } }
                        tr { td { "Reserved" } td class="num" { (n_reserved) } }
                        tr { td { "Discovered" } td class="num" { (reconcile.discovered.len()) } }
                    }
                }
            }
            section {
                h2 { "Your Reservations" }
                @if my_reservations.is_empty() {
                    p class="muted" { "No active reservations." }
                } @else {
                    table {
                        thead { tr { th { "Device" } th { "Name" } th { "" } } }
                        tbody {
                            @for r in &my_reservations {
                                tr {
                                    td { a href=(format!("/device/{}", r.device_id)) { (r.device_id) } }
                                    td { (r.device_name.as_deref().unwrap_or("—")) }
                                    td {
                                        form method="post" action=(format!("/api/release/{}", r.device_id))
                                            style="display:inline"
                                            hx-post=(format!("/api/release/{}", r.device_id))
                                            hx-target="closest tr"
                                            hx-swap="outerHTML" {
                                            button type="submit" { "release" }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        },
    ))
}

pub async fn devices_page(
    UiUser(user): UiUser,
    State(state): State<AppState>,
) -> Result<Markup, Redirect> {
    let devices = render_devices_section(&state)
        .await
        .map_err(|_| Redirect::to("/login"))?;

    Ok(layout(
        "Devices — Remote Pi",
        nav(&user.username, user.is_admin),
        html! {
            div class="toolbar" {
                h2 { "Devices" }
                form
                    method="post"
                    action="/devices/rescan"
                    class="inline-form"
                    hx-post="/devices/rescan"
                    hx-target="#device-section"
                    hx-swap="innerHTML"
                {
                    button type="submit" { "rescan" }
                }
            }
            div id="device-section" {
                (devices)
            }
        },
    ))
}

pub(crate) async fn render_devices_section(state: &AppState) -> crate::error::AppResult<Markup> {
    let reconcile = state.reconcile().await?;
    Ok(devices_section(&reconcile.devices, &reconcile.discovered))
}

fn devices_section(devices: &[DeviceDto], discovered: &[DiscoveredDeviceDto]) -> Markup {
    html! {
        section {
            h3 { "Registered" }
            @if devices.is_empty() {
                p class="muted" { "No registered devices." }
            } @else {
                table {
                    thead {
                        tr {
                            th { "" }
                            th { "ID" }
                            th { "Name" }
                            th { "Key" }
                            th { "Serial" }
                            th { "Tags" }
                            th { "TTY" }
                            th { "" }
                        }
                    }
                    tbody {
                        @for device in devices {
                            tr {
                                td { (state_dot(device.state)) }
                                td { a href=(format!("/device/{}", device.id)) { (device.id) } }
                                td { (device.name.as_deref().unwrap_or("—")) }
                                td { code class="dim" { (truncate(&device.device_key, 24)) } }
                                td { (device.usb_serial.as_deref().unwrap_or("—")) }
                                td {
                                    @for (k, v) in &device.tags {
                                        code class="tag" { (k) "=" (v) }
                                        " "
                                    }
                                }
                                td { code class="dim" { (device.tty_path.as_deref().unwrap_or("—")) } }
                                td class="actions" {
                                    @if device.state == DeviceState::Online {
                                        form
                                            method="post"
                                            action=(format!("/devices/{}/reserve", device.id))
                                            class="inline-form"
                                            hx-post=(format!("/devices/{}/reserve", device.id))
                                            hx-target="#device-section"
                                            hx-swap="innerHTML"
                                        {
                                            button type="submit" { "reserve" }
                                        }
                                    }
                                    @if device.state == DeviceState::Online || device.state == DeviceState::Offline {
                                        form
                                            method="post"
                                            action=(format!("/devices/{}/delete", device.id))
                                            class="inline-form"
                                            hx-post=(format!("/devices/{}/delete", device.id))
                                            hx-target="#device-section"
                                            hx-swap="innerHTML"
                                            hx-confirm="Unregister this device?"
                                        {
                                            button type="submit" { "unreg" }
                                        }
                                    }
                                    @if device.state != DeviceState::Offline {
                                        span class="power-group" {
                                            form
                                                method="post"
                                                action=(format!("/devices/{}/power", device.id))
                                                class="inline-form"
                                                hx-post=(format!("/devices/{}/power", device.id))
                                                hx-target="#device-section"
                                                hx-swap="innerHTML"
                                            {
                                                input type="hidden" name="action" value="on";
                                                button type="submit" title="Power On" { "▲" }
                                            }
                                            form
                                                method="post"
                                                action=(format!("/devices/{}/power", device.id))
                                                class="inline-form"
                                                hx-post=(format!("/devices/{}/power", device.id))
                                                hx-target="#device-section"
                                                hx-swap="innerHTML"
                                            {
                                                input type="hidden" name="action" value="off";
                                                button type="submit" title="Power Off" { "▼" }
                                            }
                                            form
                                                method="post"
                                                action=(format!("/devices/{}/power", device.id))
                                                class="inline-form"
                                                hx-post=(format!("/devices/{}/power", device.id))
                                                hx-target="#device-section"
                                                hx-swap="innerHTML"
                                            {
                                                input type="hidden" name="action" value="cycle";
                                                button type="submit" title="Power Cycle" { "↻" }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        section {
            h3 { "Discovered (unregistered)" }
            @if discovered.is_empty() {
                p class="muted" { "No unregistered devices found." }
            } @else {
                table {
                    thead {
                        tr {
                            th { "Key" }
                            th { "Serial" }
                            th { "Manufacturer" }
                            th { "Product" }
                            th { "TTY" }
                            th { "USB Path" }
                            th { "" }
                        }
                    }
                    tbody {
                        @for device in discovered {
                            tr {
                                td { code { (truncate(&device.device_key, 24)) } }
                                td { (device.usb_serial.as_deref().unwrap_or("—")) }
                                td { (device.manufacturer.as_deref().unwrap_or("—")) }
                                td { (device.product.as_deref().unwrap_or("—")) }
                                td { code class="dim" { (&device.tty_path) } }
                                td { code class="dim" { (&device.usb_path) } }
                                td {
                                    form
                                        method="post"
                                        action="/devices/register"
                                        class="inline-form"
                                        hx-post="/devices/register"
                                        hx-target="#device-section"
                                        hx-swap="innerHTML"
                                    {
                                        input type="hidden" name="device_key" value=(&device.device_key);
                                        button type="submit" { "register" }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

pub async fn keys(UiUser(user): UiUser, State(state): State<AppState>) -> Result<Markup, Redirect> {
    let keys = state
        .list_api_keys(user.id)
        .await
        .map_err(|_| Redirect::to("/login"))?;
    Ok(layout(
        "Keys — Remote Pi",
        nav(&user.username, user.is_admin),
        html! {
            h2 { "API Keys" }
            form
                hx-post="/keys"
                hx-target="#keys-list"
                hx-swap="beforeend"
                method="post"
            {
                div class="field-row" {
                    label for="key-name" { "name" }
                    input type="text" name="name" id="key-name" required;
                    button type="submit" { "create" }
                }
            }
            div id="key-flash" {}
            ul id="keys-list" {
                @for key in keys {
                    li {
                        code { (key.name) }
                        " — "
                        (key.created)
                        @if let Some(last) = &key.last_used {
                            " (last used: " (last) ")"
                        }
                        " "
                        form method="post" action=(format!("/keys/{}/delete", key.id)) style="display:inline" {
                            button type="submit"
                                hx-post=(format!("/keys/{}/delete", key.id))
                                hx-target="closest li"
                                hx-swap="outerHTML"
                                hx-confirm="Revoke this key?" { "revoke" }
                        }
                    }
                }
            }
        },
    ))
}

pub async fn users(
    UiAdminUser(user): UiAdminUser,
    State(state): State<AppState>,
) -> Result<Markup, Redirect> {
    let users = state
        .list_users()
        .await
        .map_err(|_| Redirect::to("/login"))?;
    Ok(layout(
        "Users — Remote Pi",
        nav(&user.username, true),
        html! {
            h2 { "Users" }
            form
                hx-post="/users"
                hx-target="#users-list"
                hx-swap="beforeend"
                method="post"
            {
                div class="field-row" {
                    label for="new-username" { "user" }
                    input type="text" name="username" id="new-username" required;
                    label for="new-password" { "pass" }
                    input type="password" name="password" id="new-password" required;
                    label { input type="checkbox" name="is_admin"; " admin" }
                    button type="submit" { "create" }
                }
            }
            ul id="users-list" {
                @for existing in users {
                    li {
                        strong { (existing.username) }
                        @if existing.is_admin {
                            " (admin)"
                        }
                    }
                }
            }
        },
    ))
}

pub async fn device_console(
    UiUser(user): UiUser,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<Markup, Redirect> {
    let device = state
        .get_device(id)
        .await
        .map_err(|_| Redirect::to("/login"))?
        .ok_or_else(|| Redirect::to("/devices"))?;

    Ok(layout(
        &format!(
            "{} — Remote Pi",
            device.name.as_deref().unwrap_or("Console")
        ),
        nav(&user.username, user.is_admin),
        html! {
            h2 { (device.name.as_deref().unwrap_or(&format!("Device {}", device.id))) }
            div class="console-controls" {
                button onclick="sendPower('on')" { "▲ on" }
                button onclick="sendPower('off')" { "▼ off" }
                button onclick="sendPower('cycle')" { "↻ cycle" }
            }
            div id="terminal" {}
            script src="https://unpkg.com/xterm@5.5.0/lib/xterm.js" {}
            link rel="stylesheet" href="https://unpkg.com/xterm@5.5.0/css/xterm.css";
            (inline_script(format!(
                "const term=new Terminal({{fontSize:13,fontFamily:'ui-monospace,monospace',theme:{{background:'#000000',foreground:'#ffffff'}}}});\
                 term.open(document.getElementById('terminal'));\
                 const p=location.protocol==='https:'?'wss:':'ws:';\
                 const ws=new WebSocket(`${{p}}//${{location.host}}/api/devices/{id}/connect`);\
                 ws.binaryType='arraybuffer';\
                 ws.onmessage=e=>{{if(typeof e.data==='string'){{try{{const m=JSON.parse(e.data);if(m.type==='error')term.writeln('\\x1b[31m'+m.message+'\\x1b[0m');}}catch{{}}return}}term.write(new Uint8Array(e.data))}};\
                 term.onData(d=>ws.send(new TextEncoder().encode(d)));\
                 window.sendPower=a=>ws.send(JSON.stringify({{type:'power',action:a}}));"
            )))
        },
    ))
}

// ── Layout helpers ─────────────────────────────────────────────────────────

fn inline_script(js: impl Into<String>) -> Markup {
    html! {
        script { (PreEscaped(js.into())) }
    }
}

fn layout(title: &str, nav: Markup, body: Markup) -> Markup {
    html! {
        (DOCTYPE)
        html {
            head {
                meta charset="utf-8";
                meta name="viewport" content="width=device-width, initial-scale=1";
                title { (title) }
                script src="https://unpkg.com/htmx.org@1.9.12" {}
                style { (PreEscaped(CSS)) }
            }
            body {
                (nav)
                main { (body) }
            }
        }
    }
}

fn nav(username: &str, is_admin: bool) -> Markup {
    html! {
        nav {
            div class="nav-links" {
                a href="/" { "dashboard" }
                a href="/devices" { "devices" }
                a href="/keys" { "keys" }
                @if is_admin {
                    a href="/users" { "users" }
                }
            }
            div class="nav-user" {
                span { (username) }
                " "
                button id="logout-btn" { "logout" }
                (inline_script(
                    "document.getElementById('logout-btn').addEventListener('click',async()=>{\
                        await fetch('/api/logout',{method:'POST'});\
                        window.location='/login';\
                    });"
                ))
            }
        }
    }
}

fn state_dot(state: DeviceState) -> &'static str {
    match state {
        DeviceState::Online => "●",
        DeviceState::Offline => "○",
        DeviceState::Reserved => "◉",
    }
}

fn truncate(s: &str, max: usize) -> String {
    if s.len() <= max {
        s.to_string()
    } else {
        format!("{}…", &s[..max - 1])
    }
}

// ── CSS ────────────────────────────────────────────────────────────────────

const CSS: &str = "\
/* modus-operandi (light) */
:root {
  --bg: #ffffff; --fg: #000000;
  --bg-alt: #f0f0f0; --fg-dim: #595959;
  --border: #9f9f9f;
  --link: #0031a9; --link-visited: #2544bb;
  --accent: #0031a9;
  --green: #006800; --red: #a60000; --yellow: #6f5500;
  --bg-flash: #d7f0ff;
}
/* modus-vivendi (dark) */
@media (prefers-color-scheme: dark) { :root {
  --bg: #000000; --fg: #ffffff;
  --bg-alt: #1e1e1e; --fg-dim: #989898;
  --border: #535353;
  --link: #79a8ff; --link-visited: #82b0ec;
  --accent: #79a8ff;
  --green: #44bc44; --red: #ff5f59; --yellow: #d0bc00;
  --bg-flash: #003f5f;
}}
*,*::before,*::after { box-sizing:border-box; margin:0; padding:0 }
html { font-size:14px }
body {
  font-family: ui-monospace,'Cascadia Code','Source Code Pro','Fira Code',monospace;
  background: var(--bg); color: var(--fg);
  max-width: 72rem; margin: 0 auto; padding: 0.5rem 1rem;
  line-height: 1.35;
}
a { color: var(--link); text-decoration: none }
a:visited { color: var(--link-visited) }
a:hover { text-decoration: underline }
h2,h3 { font-size: 1rem; font-weight: 600; margin: 1rem 0 0.25rem; border-bottom: 1px solid var(--border); padding-bottom: 0.15rem }
p.muted { color: var(--fg-dim); font-style: italic; margin: 0.25rem 0 }
nav {
  display: flex; justify-content: space-between; align-items: center;
  border-bottom: 1px solid var(--border); padding: 0.35rem 0; margin-bottom: 0.5rem;
}
.nav-links { display: flex; gap: 1rem }
.nav-links a { font-weight: 600 }
.nav-user { color: var(--fg-dim) }
table { width: 100%; border-collapse: collapse; font-size: 0.9rem; margin: 0.25rem 0 0.5rem }
th { text-align: left; color: var(--fg-dim); font-weight: 400; border-bottom: 1px solid var(--border); padding: 0.15rem 0.4rem }
td { padding: 0.15rem 0.4rem; border-bottom: 1px solid var(--bg-alt) }
td.num { font-variant-numeric: tabular-nums; text-align: right }
td.actions { white-space: nowrap }
code { font-family: inherit }
code.dim { color: var(--fg-dim) }
code.tag { background: var(--bg-alt); padding: 0 0.2rem; border-radius: 2px; font-size: 0.85rem }
.toolbar { display: flex; align-items: baseline; gap: 1rem }
.toolbar h2 { border-bottom: none; margin-bottom: 0 }
button, input[type=submit] {
  font-family: inherit; font-size: 0.85rem;
  background: var(--bg-alt); color: var(--fg); border: 1px solid var(--border);
  padding: 0.15rem 0.5rem; cursor: pointer;
}
button:hover, input[type=submit]:hover { background: var(--border); color: var(--bg) }
input[type=text], input[type=password] {
  font-family: inherit; font-size: 0.9rem;
  background: var(--bg); color: var(--fg); border: 1px solid var(--border);
  padding: 0.15rem 0.3rem;
}
.field { margin: 0.35rem 0 }
.field label { display: block; color: var(--fg-dim); font-size: 0.85rem }
.field-row { display: flex; align-items: center; gap: 0.5rem; margin: 0.35rem 0 }
.field-row label { color: var(--fg-dim) }
.inline-form { display: inline }
.login-shell { min-height: min(70vh, 32rem); display: grid; place-items: center }
.login-box { width: min(100%, 20rem); }
.login-box h1 { font-size: 1.2rem; margin-bottom: 1rem; text-align: center }
.login-box input, .login-box button { width: 100% }
.login-box .field { text-align: left }
.login-box button { width: 100%; margin-top: 0.5rem }
#login-status { color: var(--red); margin-top: 0.5rem }
.flash { background: var(--bg-flash); padding: 0.3rem 0.5rem; margin: 0.5rem 0; border: 1px solid var(--accent); font-size: 0.85rem; word-break: break-all }
ul { list-style: none; margin: 0.25rem 0 }
li { padding: 0.1rem 0 }
li + li { border-top: 1px solid var(--bg-alt) }
.stats table { max-width: 16rem }
.console-controls { display: flex; gap: 0.5rem; margin: 0.5rem 0 }
#terminal { margin: 0.5rem 0; min-height: 400px }
.power-group { display: inline-flex; gap: 0.15rem }
.power-group button { padding: 0.1rem 0.25rem; font-size: 0.8rem }
";

#[cfg(test)]
mod tests {
    use super::inline_script;

    #[test]
    fn inline_script_does_not_html_escape_javascript() {
        let rendered = inline_script("const body = { foo: 'bar' };").into_string();
        assert!(rendered.contains("const body = { foo: 'bar' };"));
        assert!(!rendered.contains("&quot;"));
        assert!(!rendered.contains("&#"));
    }
}
