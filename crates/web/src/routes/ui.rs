use std::collections::{BTreeMap, HashMap};

use axum::extract::{Path, State};
use axum::response::Redirect;
use maud::{html, Markup, PreEscaped, DOCTYPE};

use crate::auth::{UiAdminUser, UiUser};
use crate::models::{DeviceDto, DeviceState, DiscoveredDeviceDto, ReservationDto, UserDto};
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
                                        form method="post" action=(format!("/release/{}", r.device_id))
                                            style="display:inline" {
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
    let devices = render_devices_section(&state, user.id)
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
                    hx-indicator="#scan-status"
                {
                    button type="submit" { "rescan" }
                }
                span id="scan-status" class="htmx-indicator muted status-indicator" { "scanning..." }
            }
            div id="device-section" {
                (devices)
            }
            (register_device_modal())
            (inline_script(
                "window.openRegisterModal=(deviceKey,label)=>{\
                    const modal=document.getElementById('register-device-modal');\
                    const form=document.getElementById('register-device-form');\
                    const title=document.getElementById('register-device-title');\
                    const key=document.getElementById('register-device-key');\
                    const status=document.getElementById('register-device-status');\
                    if(!modal||!form||!title||!key){return}\
                    form.reset();\
                    key.value=deviceKey;\
                    title.textContent=label||deviceKey;\
                    if(status)status.textContent='';\
                    if(typeof modal.showModal==='function'){modal.showModal();}else{modal.setAttribute('open','open');}\
                };\
                window.closeRegisterModal=()=>{\
                    const modal=document.getElementById('register-device-modal');\
                    if(!modal){return}\
                    if(typeof modal.close==='function'){modal.close();}else{modal.removeAttribute('open');}\
                };\
                document.addEventListener('submit',async event=>{\
                    const form=event.target;\
                    if(!(form instanceof HTMLFormElement)||form.id!=='register-device-form'){return}\
                    event.preventDefault();\
                    const status=document.getElementById('register-device-status');\
                    if(status)status.textContent='registering...';\
                    const response=await fetch('/devices/register',{method:'POST',body:new URLSearchParams(new FormData(form))});\
                    const body=await response.text();\
                    if(response.ok){\
                        document.getElementById('device-section').innerHTML=body;\
                        window.closeRegisterModal();\
                        return;\
                    }\
                    let message='registration failed';\
                    try{message=JSON.parse(body).error||message;}catch{if(body.trim())message=body.trim();}\
                    if(status)status.textContent=message;\
                });"
            ))
        },
    ))
}

pub(crate) async fn render_devices_section(
    state: &AppState,
    current_user_id: i64,
) -> crate::error::AppResult<Markup> {
    let reconcile = state.reconcile().await?;
    let reservations = state.list_reservations().await?;
    Ok(devices_section(
        &reconcile.devices,
        &reconcile.discovered,
        &reservations,
        current_user_id,
    ))
}

fn devices_section(
    devices: &[DeviceDto],
    discovered: &[DiscoveredDeviceDto],
    reservations: &[ReservationDto],
    current_user_id: i64,
) -> Markup {
    let reservation_owners: HashMap<i64, i64> = reservations
        .iter()
        .map(|reservation| (reservation.device_id, reservation.user_id))
        .collect();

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
                            @let reserved_by = reservation_owners.get(&device.id).copied();
                            @let reserved_by_me = reserved_by == Some(current_user_id);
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
                                    @if device.state == DeviceState::Online && reserved_by.is_none() {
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
                                    @if let Some(owner_id) = reserved_by {
                                        span class="reservation-note" {
                                            @if owner_id == current_user_id {
                                                "mine"
                                            } @else {
                                                "held"
                                            }
                                        }
                                    }
                                    @if reserved_by_me {
                                        form
                                            method="post"
                                            action=(format!("/devices/{}/release", device.id))
                                            class="inline-form"
                                            hx-post=(format!("/devices/{}/release", device.id))
                                            hx-target="#device-section"
                                            hx-swap="innerHTML"
                                        {
                                            button type="submit" { "release" }
                                        }
                                    }
                                    @if reserved_by.is_none()
                                        && (device.state == DeviceState::Online
                                            || device.state == DeviceState::Offline) {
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
                                    @if reserved_by_me {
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
                                            @if device.state != DeviceState::Offline {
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
        }
        section {
            h3 { "Scanned Tree" }
            (scanned_tree(devices, discovered))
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
                                    button
                                        type="button"
                                        data-key=(&device.device_key)
                                        data-label=(register_modal_label(device))
                                        onclick="openRegisterModal(this.dataset.key,this.dataset.label)"
                                    {
                                        "register"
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

#[derive(Default)]
struct ScanTreeNode {
    children: BTreeMap<u16, ScanTreeNode>,
    leaves: Vec<ScannedLeaf>,
}

#[derive(Clone)]
struct ScannedLeaf {
    usb_path: String,
    tty_path: String,
    device_key: String,
    label: String,
    status: String,
    device_id: Option<i64>,
}

fn scanned_tree(devices: &[DeviceDto], discovered: &[DiscoveredDeviceDto]) -> Markup {
    let mut roots = BTreeMap::<u16, ScanTreeNode>::new();
    let mut misc = Vec::new();

    for device in devices {
        let Some(usb_path) = device.usb_path.clone() else {
            continue;
        };
        let leaf = ScannedLeaf {
            usb_path,
            tty_path: device.tty_path.clone().unwrap_or_else(|| "—".to_string()),
            device_key: device.device_key.clone(),
            label: device
                .name
                .clone()
                .unwrap_or_else(|| format!("device {}", device.id)),
            status: format!("#{} {}", device.id, device.state),
            device_id: Some(device.id),
        };
        insert_scan_leaf(&mut roots, &mut misc, leaf);
    }

    for device in discovered {
        let leaf = ScannedLeaf {
            usb_path: device.usb_path.clone(),
            tty_path: device.tty_path.clone(),
            device_key: device.device_key.clone(),
            label: register_modal_label(device),
            status: "unregistered".to_string(),
            device_id: None,
        };
        insert_scan_leaf(&mut roots, &mut misc, leaf);
    }

    if roots.is_empty() && misc.is_empty() {
        return html! {
            p class="muted" { "No scanned devices right now." }
        };
    }

    html! {
        ul class="scan-tree" {
            @for (bus, node) in &roots {
                li {
                    span class="scan-branch" { "bus " (bus) }
                    (scan_tree_children(node))
                }
            }
            @if !misc.is_empty() {
                li {
                    span class="scan-branch" { "other" }
                    ul {
                        @for leaf in &misc {
                            (scan_tree_leaf(leaf))
                        }
                    }
                }
            }
        }
    }
}

fn insert_scan_leaf(
    roots: &mut BTreeMap<u16, ScanTreeNode>,
    misc: &mut Vec<ScannedLeaf>,
    leaf: ScannedLeaf,
) {
    let Some((bus, ports)) = parse_usb_path(&leaf.usb_path) else {
        misc.push(leaf);
        return;
    };

    let mut node = roots.entry(bus).or_default();
    for port in ports {
        node = node.children.entry(port).or_default();
    }
    node.leaves.push(leaf);
}

fn parse_usb_path(usb_path: &str) -> Option<(u16, Vec<u16>)> {
    let (bus, ports) = usb_path.split_once('-')?;
    let bus = bus.parse().ok()?;
    let ports = ports
        .split('.')
        .map(|segment| segment.parse().ok())
        .collect::<Option<Vec<u16>>>()?;
    Some((bus, ports))
}

fn scan_tree_children(node: &ScanTreeNode) -> Markup {
    html! {
        ul {
            @for (port, child) in &node.children {
                li {
                    span class="scan-branch" { "port " (port) }
                    (scan_tree_children(child))
                }
            }
            @for leaf in &node.leaves {
                (scan_tree_leaf(leaf))
            }
        }
    }
}

fn scan_tree_leaf(leaf: &ScannedLeaf) -> Markup {
    html! {
        li class="scan-leaf" title=(&leaf.device_key) {
            @if let Some(id) = leaf.device_id {
                a href=(format!("/device/{id}")) { (&leaf.label) }
            } @else {
                span { (&leaf.label) }
            }
            " "
            span class="muted" { (&leaf.status) }
            " "
            code class="dim" { (&leaf.tty_path) }
        }
    }
}

fn register_modal_label(device: &DiscoveredDeviceDto) -> String {
    let mut parts = Vec::new();
    if let Some(manufacturer) = device.manufacturer.as_deref() {
        parts.push(manufacturer.to_string());
    }
    if let Some(product) = device.product.as_deref() {
        parts.push(product.to_string());
    }
    if let Some(serial) = device.usb_serial.as_deref() {
        parts.push(serial.to_string());
    }

    if parts.is_empty() {
        device.device_key.clone()
    } else {
        parts.join(" / ")
    }
}

fn register_device_modal() -> Markup {
    html! {
        dialog id="register-device-modal" class="modal" {
            form id="register-device-form" class="modal-form" {
                h3 { "Register Device" }
                p class="muted" {
                    "Create a tracked device entry for "
                    strong id="register-device-title" { "device" }
                    "."
                }
                input type="hidden" name="device_key" id="register-device-key";
                div class="field" {
                    label for="register-device-name" { "name" }
                    input type="text" name="name" id="register-device-name";
                }
                div class="field" {
                    label for="register-device-tags" { "tags" }
                    textarea
                        name="tags_text"
                        id="register-device-tags"
                        rows="4"
                        placeholder=("board=pi-1\nsite=rack-a") {}
                }
                div id="register-device-status" class="muted modal-status" {}
                div class="modal-actions" {
                    button type="button" onclick="closeRegisterModal()" { "cancel" }
                    button type="submit" { "register" }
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
            (inline_script(
                "window.copyFlash=async el=>{\
                    const text=el.dataset.copy;\
                    if(!text){return}\
                    try{await navigator.clipboard.writeText(text);}catch{return}\
                    const hint=el.querySelector('[data-copy-hint]');\
                    if(hint){hint.textContent=' copied'}\
                };"
            ))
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
                    (user_list_item(&existing, user.id))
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
        .reconcile()
        .await
        .map_err(|_| Redirect::to("/login"))?
        .devices
        .into_iter()
        .find(|device| device.id == id)
        .ok_or_else(|| Redirect::to("/devices"))?;
    let reservations = state
        .list_reservations()
        .await
        .map_err(|_| Redirect::to("/login"))?;
    let reservation = reservations.iter().find(|entry| entry.device_id == id);
    let reserved_by_me = reservation.map(|entry| entry.user_id) == Some(user.id);

    Ok(layout(
        &format!(
            "{} — Remote Pi",
            device.name.as_deref().unwrap_or("Console")
        ),
        nav(&user.username, user.is_admin),
        html! {
            h2 { (device.name.as_deref().unwrap_or(&format!("Device {}", device.id))) }
            table class="detail-table" {
                tbody {
                    tr { td { "state" } td { (device.state) } }
                    tr { td { "key" } td { code { (&device.device_key) } } }
                    tr { td { "serial" } td { (device.usb_serial.as_deref().unwrap_or("—")) } }
                    tr { td { "tty" } td { code class="dim" { (device.tty_path.as_deref().unwrap_or("—")) } } }
                    tr { td { "usb path" } td { code class="dim" { (device.usb_path.as_deref().unwrap_or("—")) } } }
                    tr {
                        td { "tags" }
                        td {
                            @if device.tags.is_empty() {
                                "—"
                            } @else {
                                @for (k, v) in &device.tags {
                                    code class="tag" { (k) "=" (v) }
                                    " "
                                }
                            }
                        }
                    }
                }
            }
            div class="console-controls" {
                @if reservation.is_none() && device.state == DeviceState::Online {
                    form method="post" action=(format!("/device/{id}/reserve")) {
                        button type="submit" { "reserve" }
                    }
                }
                @if reserved_by_me {
                    form method="post" action=(format!("/device/{id}/release")) {
                        button type="submit" { "release" }
                    }
                }
            }
            @if reserved_by_me {
                div class="console-controls" {
                    button onclick="sendPower('on')" { "▲ on" }
                    @if device.state != DeviceState::Offline {
                        button onclick="sendPower('off')" { "▼ off" }
                        button onclick="sendPower('cycle')" { "↻ cycle" }
                    }
                }
                div id="console-status" class="muted console-status" {}
                (inline_script(format!(
                    "window.sendPower=async action=>{{\
                        const status=document.getElementById('console-status');\
                        if(status)status.textContent='power '+action+'...';\
                        try{{\
                            const response=await fetch('/api/devices/{id}/power',{{\
                                method:'POST',\
                                headers:{{'Content-Type':'application/json'}},\
                                body:JSON.stringify({{action}})\
                            }});\
                            if(!response.ok){{\
                                let message='power '+action+' failed';\
                                try{{const data=await response.json();message=data.error||message;}}catch{{}}\
                                throw new Error(message);\
                            }}\
                            if(status)status.textContent='power '+action+' ok';\
                        }}catch(error){{\
                            const message=error instanceof Error?error.message:String(error);\
                            if(status)status.textContent=message;\
                            console.error('power request failed',message);\
                        }}\
                    }};"
                )))
                @if device.state == DeviceState::Offline {
                    p class="muted" { "Device is offline. Power it on to bring the serial console back." }
                } @else {
                    div id="terminal" {}
                    script src="https://cdnjs.cloudflare.com/ajax/libs/xterm/5.5.0/xterm.js" {}
                    link rel="stylesheet" href="https://cdnjs.cloudflare.com/ajax/libs/xterm/5.5.0/xterm.css";
                    (inline_script(format!(
                        "const status=document.getElementById('console-status');\
                         if(typeof Terminal==='undefined'){{\
                            if(status)status.textContent='terminal UI failed to load';\
                         }}else{{\
                         const term=new Terminal({{fontSize:13,fontFamily:'ui-monospace,monospace',theme:{{background:'#000000',foreground:'#ffffff'}}}});\
                         term.open(document.getElementById('terminal'));\
                         const p=location.protocol==='https:'?'wss:':'ws:';\
                         const ws=new WebSocket(`${{p}}//${{location.host}}/api/devices/{id}/connect`);\
                         ws.binaryType='arraybuffer';\
                         ws.onmessage=e=>{{if(typeof e.data==='string'){{try{{const m=JSON.parse(e.data);if(m.type==='error')term.writeln('\\x1b[31m'+m.message+'\\x1b[0m');}}catch{{}}return}}term.write(new Uint8Array(e.data))}};\
                         ws.onerror=()=>{{if(status)status.textContent='serial websocket error';}};\
                         term.onData(d=>ws.send(new TextEncoder().encode(d)));\
                         }}"
                    )))
                }
            } @else if let Some(reservation) = reservation {
                p class="muted" {
                    "Reserved by "
                    (reservation.username.as_str())
                    ". Reserve ownership is required for terminal and power controls."
                }
            } @else {
                p class="muted" {
                    @if device.state == DeviceState::Online {
                        "Reserve this device to access terminal and power controls."
                    } @else {
                        "This device is offline right now."
                    }
                }
            }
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

pub(crate) fn user_list_item(user: &UserDto, current_user_id: i64) -> Markup {
    html! {
        li {
            strong { (user.username) }
            @if user.is_admin {
                " (admin)"
            }
            @if user.id != current_user_id {
                " "
                form
                    method="post"
                    action=(format!("/users/{}/role", user.id))
                    class="inline-form"
                    hx-post=(format!("/users/{}/role", user.id))
                    hx-target="closest li"
                    hx-swap="outerHTML"
                {
                    input
                        type="hidden"
                        name="is_admin"
                        value=(if user.is_admin { "false" } else { "true" });
                    button type="submit" {
                        @if user.is_admin {
                            "demote"
                        } @else {
                            "promote"
                        }
                    }
                }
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
.muted { color: var(--fg-dim) }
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
input[type=text], input[type=password], textarea {
  font-family: inherit; font-size: 0.9rem;
  background: var(--bg); color: var(--fg); border: 1px solid var(--border);
  padding: 0.15rem 0.3rem;
}
textarea { width: 100%; resize: vertical }
.field { margin: 0.35rem 0 }
.field label { display: block; color: var(--fg-dim); font-size: 0.85rem }
.field-row { display: flex; align-items: center; gap: 0.5rem; margin: 0.35rem 0 }
.field-row label { color: var(--fg-dim) }
.inline-form { display: inline }
.htmx-indicator { display: none }
.htmx-request.htmx-indicator { display: inline }
.login-shell { min-height: min(70vh, 32rem); display: grid; place-items: center }
.login-box { width: min(100%, 20rem); }
.login-box h1 { font-size: 1.2rem; margin-bottom: 1rem; text-align: center }
.login-box input, .login-box button { width: 100% }
.login-box .field { text-align: left }
.login-box button { width: 100%; margin-top: 0.5rem }
#login-status { color: var(--red); margin-top: 0.5rem }
.flash { background: var(--bg-flash); padding: 0.3rem 0.5rem; margin: 0.5rem 0; border: 1px solid var(--accent); font-size: 0.85rem; word-break: break-all }
.flash-copy { cursor: pointer }
.flash-copy:focus { outline: 1px solid var(--accent) }
ul { list-style: none; margin: 0.25rem 0 }
li { padding: 0.1rem 0 }
li + li { border-top: 1px solid var(--bg-alt) }
.stats table { max-width: 16rem }
.detail-table { max-width: 42rem }
.detail-table td:first-child { width: 6rem; color: var(--fg-dim) }
.console-controls { display: flex; gap: 0.5rem; margin: 0.5rem 0 }
.console-status { min-height: 1.2rem; margin: 0.25rem 0 }
#terminal { margin: 0.5rem 0; min-height: 400px }
.power-group { display: inline-flex; gap: 0.15rem }
.power-group button { padding: 0.1rem 0.25rem; font-size: 0.8rem }
.reservation-note, .status-indicator { color: var(--fg-dim); margin-right: 0.35rem }
.scan-tree ul { margin-left: 1rem }
.scan-tree li { border: none; padding: 0.1rem 0 }
.scan-branch { color: var(--fg-dim) }
.scan-leaf { display: flex; gap: 0.4rem; align-items: baseline; flex-wrap: wrap }
.modal { width: min(32rem, calc(100vw - 2rem)); margin: auto; border: 1px solid var(--border); background: var(--bg); color: var(--fg); padding: 0; }
.modal::backdrop { background: rgba(0, 0, 0, 0.45) }
.modal-form { padding: 1rem }
.modal-status { min-height: 1.2rem; margin-top: 0.5rem }
.modal-actions { display: flex; justify-content: flex-end; gap: 0.5rem; margin-top: 0.75rem }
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
