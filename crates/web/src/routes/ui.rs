use axum::extract::{Path, State};
use axum::http::HeaderMap;
use maud::{html, Markup, PreEscaped, DOCTYPE};
use tracing::debug;

use crate::auth::{AdminUser, CurrentUser};
use crate::error::{AppError, AppResult};
use crate::state::AppState;

pub async fn root(State(state): State<AppState>, headers: HeaderMap) -> AppResult<Markup> {
    match state.authenticate_headers(&headers).await? {
        Some(user) => {
            debug!(user_id = user.id, username = %user.username, "rendering authenticated dashboard");
            let reconcile = state.reconcile().await?;
            let reservations = state.list_reservations().await?;
            Ok(layout(
                "Remote Pi Dashboard",
                html! {
                    (nav(Some(&user.username), user.is_admin))
                    h1 { "Dashboard" }
                    p { "Registered devices, live discovery state, and active reservations." }
                    h2 { "Devices" }
                    (device_table(&reconcile.devices))
                    h2 { "Reservations" }
                    ul {
                        @for reservation in reservations {
                            li {
                                (format!(
                                    "device {} reserved by {}",
                                    reservation.device_id, reservation.username
                                ))
                            }
                        }
                    }
                },
            ))
        }
        None => {
            debug!("rendering unauthenticated login page");
            Ok(layout(
                "Remote Pi Login",
                html! {
                    h1 { "Remote Pi" }
                    p { "Sign in with your admin-created account." }
                    form id="login-form" {
                        label for="username" { "Username" }
                        input type="text" name="username" id="username";
                        label for="password" { "Password" }
                        input type="password" name="password" id="password";
                        button type="submit" { "Login" }
                    }
                    pre id="login-status" {}
                    (inline_script(
                        "document.getElementById('login-form').addEventListener('submit', async (event) => {\
                            event.preventDefault();\
                            const form = new FormData(event.target);\
                            const body = JSON.stringify({ username: form.get('username'), password: form.get('password') });\
                            const response = await fetch('/api/login', { method: 'POST', headers: { 'Content-Type': 'application/json' }, body });\
                            if (response.ok) { window.location.reload(); return; }\
                            const payload = await response.json();\
                            document.getElementById('login-status').textContent = payload.error || 'login failed';\
                        });"
                    ))
                },
            ))
        }
    }
}

pub async fn discovered(
    CurrentUser(user): CurrentUser,
    State(state): State<AppState>,
) -> AppResult<Markup> {
    let reconcile = state.reconcile().await?;
    Ok(layout(
        "Discovered Devices",
        html! {
            (nav(Some(&user.username), user.is_admin))
            h1 { "Discovered Devices" }
            p { "Eligible USB serial devices that have not been registered yet." }
            ul {
                @for device in reconcile.discovered {
                    li {
                        code { (device.device_key) }
                        " "
                        (device.tty_path)
                        " "
                        (device.usb_path)
                    }
                }
            }
        },
    ))
}

pub async fn keys(
    CurrentUser(user): CurrentUser,
    State(state): State<AppState>,
) -> AppResult<Markup> {
    let keys = state.list_api_keys(user.id).await?;
    Ok(layout(
        "API Keys",
        html! {
            (nav(Some(&user.username), user.is_admin))
            h1 { "API Keys" }
            p { "Create keys via the JSON API. This page shows the keys currently on your account." }
            ul {
                @for key in keys {
                    li {
                        code { (key.id) }
                        " "
                        (key.name)
                        " "
                        (key.created)
                    }
                }
            }
        },
    ))
}

pub async fn users(AdminUser(user): AdminUser, State(state): State<AppState>) -> AppResult<Markup> {
    let users = state.list_users().await?;
    Ok(layout(
        "Users",
        html! {
            (nav(Some(&user.username), true))
            h1 { "Users" }
            form
                hx-post="/users"
                hx-target="#users-list"
                hx-swap="beforeend"
                method="post"
            {
                label for="new-username" { "Username" }
                input type="text" name="username" id="new-username";
                label for="new-password" { "Password" }
                input type="password" name="password" id="new-password";
                label {
                    input type="checkbox" name="is_admin";
                    " Admin"
                }
                button type="submit" { "Create User" }
            }
            ul id="users-list" {
                @for existing in users {
                    li {
                        strong { (existing.username) }
                        " "
                        @if existing.is_admin {
                            span { "(admin)" }
                        }
                    }
                }
            }
        },
    ))
}

pub async fn device_console(
    CurrentUser(user): CurrentUser,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> AppResult<Markup> {
    let device = state
        .get_device(id)
        .await?
        .ok_or_else(|| AppError::NotFound("device".to_string()))?;

    Ok(layout(
        "Device Console",
        html! {
            (nav(Some(&user.username), user.is_admin))
            h1 { (device.name.clone().unwrap_or_else(|| format!("Device {}", device.id))) }
            p { "xterm.js-backed console for the reserved device." }
            div id="terminal" {}
            div class="controls" {
                button onclick="sendPower('on')" { "Power On" }
                button onclick="sendPower('off')" { "Power Off" }
                button onclick="sendPower('cycle')" { "Power Cycle" }
            }
            script src="https://unpkg.com/xterm@5.5.0/lib/xterm.js" {}
            (inline_script(format!(
                "const term = new Terminal();\
                 term.open(document.getElementById('terminal'));\
                 const protocol = window.location.protocol === 'https:' ? 'wss:' : 'ws:';\
                 const socket = new WebSocket(`${{protocol}}//${{window.location.host}}/api/devices/{id}/connect`);\
                 socket.binaryType = 'arraybuffer';\
                 socket.onmessage = (event) => {{\
                    if (typeof event.data === 'string') {{ term.writeln(event.data); return; }}\
                    term.write(new TextDecoder().decode(event.data));\
                 }};\
                 term.onData((data) => socket.send(new TextEncoder().encode(data)));\
                 window.sendPower = (action) => socket.send(JSON.stringify({{ type: 'power', action }}));"
            )))
        },
    ))
}

fn inline_script(js: impl Into<String>) -> Markup {
    html! {
        script { (PreEscaped(js.into())) }
    }
}

fn layout(title: &str, body: Markup) -> Markup {
    html! {
        (DOCTYPE)
        html {
            head {
                meta charset="utf-8";
                meta name="viewport" content="width=device-width, initial-scale=1";
                title { (title) }
                script src="https://unpkg.com/htmx.org@1.9.12" {}
                style {
                    "body{font-family: ui-sans-serif,system-ui,sans-serif;max-width:960px;margin:0 auto;padding:2rem;background:#f4f1ea;color:#182028}\
                     nav{display:flex;gap:1rem;margin-bottom:2rem}\
                     table{width:100%;border-collapse:collapse}\
                     th,td{padding:.5rem;border-bottom:1px solid #d8d1c2;text-align:left}\
                     input,button{padding:.5rem;margin:.25rem 0}\
                     #terminal{min-height:320px;background:#111;color:#f5f5f5;padding:1rem;margin:1rem 0}"
                }
            }
            body { (body) }
        }
    }
}

fn nav(username: Option<&str>, is_admin: bool) -> Markup {
    html! {
        nav {
            a href="/" { "Dashboard" }
            a href="/discovered" { "Discovered" }
            a href="/keys" { "Keys" }
            @if is_admin {
                a href="/users" { "Users" }
            }
            @if let Some(username) = username {
                span { (username) }
            }
        }
    }
}

fn device_table(devices: &[crate::models::DeviceDto]) -> Markup {
    html! {
        table {
            thead {
                tr {
                    th { "ID" }
                    th { "Name" }
                    th { "State" }
                    th { "Tags" }
                }
            }
            tbody {
                @for device in devices {
                    tr {
                        td { a href=(format!("/device/{}", device.id)) { (device.id) } }
                        td { (device.name.clone().unwrap_or_else(|| device.device_key.clone())) }
                        td { (device.state.to_string()) }
                        td {
                            @for (key, value) in &device.tags {
                                code { (format!("{key}={value} ")) }
                            }
                        }
                    }
                }
            }
        }
    }
}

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
