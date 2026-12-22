//! Native D-Bus service bindings via `gtk4::gio::DBusConnection` (zero CLI wrappers).
//! Supports NetworkManager, BlueZ, UDisks2, timedate1, hostname1, login1, UPower, and Accounts.

use std::fs;
use std::net::Ipv4Addr;

use gtk4::gio;
use gtk4::glib;
use gtk4::glib::variant::{ObjectPath, ToVariant};

fn empty_dict_sv() -> glib::Variant {
    glib::Variant::array_from_iter_with_type(
        glib::VariantTy::new("{sv}").expect("valid {sv} type"),
        std::iter::empty::<glib::Variant>(),
    )
}

fn system_bus() -> Result<gio::DBusConnection, String> {
    gio::bus_get_sync(gio::BusType::System, gio::Cancellable::NONE)
        .map_err(|e| format!("Sistem D-Bus bağlantısı kurulamadı: {e}"))
}

fn call_sync(
    conn: &gio::DBusConnection,
    bus_name: &str,
    path: &str,
    iface: &str,
    method: &str,
    params: Option<&glib::Variant>,
    timeout_ms: i32,
) -> Result<glib::Variant, String> {
    conn.call_sync(
        Some(bus_name),
        path,
        iface,
        method,
        params,
        None,
        gio::DBusCallFlags::NONE,
        timeout_ms,
        gio::Cancellable::NONE,
    )
    .map_err(|e| format!("{iface}.{method}: {e}"))
}

fn get_prop(
    conn: &gio::DBusConnection,
    bus_name: &str,
    path: &str,
    iface: &str,
    prop: &str,
) -> Option<glib::Variant> {
    let args = (iface, prop).to_variant();
    let res = call_sync(
        conn,
        bus_name,
        path,
        "org.freedesktop.DBus.Properties",
        "Get",
        Some(&args),
        1800,
    )
    .ok()?;
    let outer = res.try_child_value(0)?;
    outer.get::<glib::Variant>()
}

fn set_prop(
    conn: &gio::DBusConnection,
    bus_name: &str,
    path: &str,
    iface: &str,
    prop: &str,
    val: glib::Variant,
) -> Result<(), String> {
    let args = (iface, prop, val).to_variant();
    let _ = call_sync(
        conn,
        bus_name,
        path,
        "org.freedesktop.DBus.Properties",
        "Set",
        Some(&args),
        2500,
    )?;
    Ok(())
}

fn unwrap_var(v: &glib::Variant) -> glib::Variant {
    if v.is_type(glib::VariantTy::VARIANT) {
        if let Some(inner) = v.get::<glib::Variant>() {
            return inner;
        }
    }
    v.clone()
}

fn dict_get(dict: &glib::Variant, target_key: &str) -> Option<glib::Variant> {
    for i in 0..dict.n_children() {
        let entry = dict.child_value(i);
        if entry.n_children() < 2 {
            continue;
        }
        let k = entry.child_value(0);
        if k.str() == Some(target_key) {
            return Some(unwrap_var(&entry.child_value(1)));
        }
    }
    None
}

fn dict_get_str(dict: &glib::Variant, key: &str) -> Option<String> {
    dict_get(dict, key)?.str().map(|s| s.to_string())
}

fn dict_get_bool(dict: &glib::Variant, key: &str) -> Option<bool> {
    dict_get(dict, key)?.get::<bool>()
}

fn dict_get_u32(dict: &glib::Variant, key: &str) -> Option<u32> {
    let v = dict_get(dict, key)?;
    v.get::<u32>().or_else(|| v.get::<i32>().map(|x| x.max(0) as u32))
}

fn dict_get_u8(dict: &glib::Variant, key: &str) -> Option<u8> {
    dict_get(dict, key)?.get::<u8>()
}

fn dict_get_bytes(dict: &glib::Variant, key: &str) -> Option<Vec<u8>> {
    let v = dict_get(dict, key)?;
    v.get::<Vec<u8>>()
}

fn variant_object_paths(v: &glib::Variant) -> Vec<String> {
    let mut out = Vec::new();
    for i in 0..v.n_children() {
        let item = v.child_value(i);
        if let Some(s) = item.str() {
            out.push(s.to_string());
        }
    }
    out
}

/* ---------------- NetworkManager D-Bus ---------------- */

#[derive(Clone, Debug)]
pub struct WifiAccessPoint {
    pub path: String,
    pub device_path: String,
    pub ssid: String,
    pub strength: u8,
    pub freq_mhz: u32,
    pub secured: bool,
    pub active: bool,
}

#[derive(Clone, Debug)]
pub struct NetDeviceInfo {
    pub path: String,
    pub iface: String,
    pub kind: String,
    pub state_label: String,
    pub connected: bool,
    pub mac: String,
    pub ipv4: String,
    pub gateway: String,
    pub dns: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct SavedConnection {
    pub path: String,
    pub id: String,
    pub conn_type: String,
}

#[derive(Clone, Debug, Default)]
pub struct NetworkSnapshot {
    pub available: bool,
    pub error: Option<String>,
    pub wireless_enabled: bool,
    pub devices: Vec<NetDeviceInfo>,
    pub access_points: Vec<WifiAccessPoint>,
    pub saved_connections: Vec<SavedConnection>,
}

const NM_BUS: &str = "org.freedesktop.NetworkManager";
const NM_PATH: &str = "/org/freedesktop/NetworkManager";
const NM_IFACE: &str = "org.freedesktop.NetworkManager";

pub fn nm_get_snapshot() -> NetworkSnapshot {
    let mut snap = NetworkSnapshot::default();
    let conn = match system_bus() {
        Ok(c) => c,
        Err(e) => {
            snap.error = Some(e);
            return snap;
        }
    };

    let Some(we_var) = get_prop(&conn, NM_BUS, NM_PATH, NM_IFACE, "WirelessEnabled") else {
        snap.error = Some("NetworkManager D-Bus servisi yanıt vermiyor.".into());
        return snap;
    };
    snap.available = true;
    snap.wireless_enabled = we_var.get::<bool>().unwrap_or(false);

    if let Ok(devs_var) = call_sync(&conn, NM_BUS, NM_PATH, NM_IFACE, "GetDevices", None, 2000) {
        let dev_arr = devs_var.child_value(0);
        for dpath in variant_object_paths(&dev_arr) {
            let dtype = get_prop(&conn, NM_BUS, &dpath, "org.freedesktop.NetworkManager.Device", "DeviceType")
                .and_then(|v| v.get::<u32>())
                .unwrap_or(0);
            if dtype != 1 && dtype != 2 {
                continue; // Only Ethernet (1) & Wi-Fi (2)
            }
            let iface = get_prop(&conn, NM_BUS, &dpath, "org.freedesktop.NetworkManager.Device", "Interface")
                .and_then(|v| v.str().map(|s| s.to_string()))
                .unwrap_or_default();
            let state = get_prop(&conn, NM_BUS, &dpath, "org.freedesktop.NetworkManager.Device", "State")
                .and_then(|v| v.get::<u32>())
                .unwrap_or(0);
            let mac = get_prop(&conn, NM_BUS, &dpath, "org.freedesktop.NetworkManager.Device", "HwAddress")
                .and_then(|v| v.str().map(|s| s.to_string()))
                .unwrap_or_else(|| "—".into());

            let (state_label, connected) = match state {
                100 => ("Bağlı".into(), true),
                70..=90 => ("Bağlanıyor...".into(), false),
                40..=60 => ("Hazırlanıyor...".into(), false),
                30 => ("Bağlantı Kesik".into(), false),
                20 => ("Kullanılamıyor".into(), false),
                _ => ("Beklemede".into(), false),
            };

            let mut ipv4 = String::from("—");
            let mut gateway = String::from("—");
            let mut dns = Vec::new();
            if let Some(ip4_path) =
                get_prop(&conn, NM_BUS, &dpath, "org.freedesktop.NetworkManager.Device", "Ip4Config")
                    .and_then(|v| v.str().map(|s| s.to_string()))
            {
                if ip4_path != "/" {
                    if let Some(addr_data) = get_prop(
                        &conn,
                        NM_BUS,
                        &ip4_path,
                        "org.freedesktop.NetworkManager.IP4Config",
                        "AddressData",
                    ) {
                        if addr_data.n_children() > 0 {
                            let first = addr_data.child_value(0);
                            if let Some(a) = dict_get_str(&first, "address") {
                                let pfx = dict_get_u32(&first, "prefix").unwrap_or(24);
                                ipv4 = format!("{a}/{pfx}");
                            }
                        }
                    }
                    if let Some(gw) = get_prop(
                        &conn,
                        NM_BUS,
                        &ip4_path,
                        "org.freedesktop.NetworkManager.IP4Config",
                        "Gateway",
                    )
                    .and_then(|v| v.str().map(|s| s.to_string()))
                    {
                        if !gw.is_empty() {
                            gateway = gw;
                        }
                    }
                    if let Some(ns_arr) = get_prop(
                        &conn,
                        NM_BUS,
                        &ip4_path,
                        "org.freedesktop.NetworkManager.IP4Config",
                        "Nameservers",
                    ) {
                        for i in 0..ns_arr.n_children() {
                            if let Some(raw_ip) = ns_arr.child_value(i).get::<u32>() {
                                // NetworkManager stores IPv4 Nameservers in host/little-endian byte order
                                let ip = Ipv4Addr::from(u32::from_be(raw_ip));
                                dns.push(ip.to_string());
                            }
                        }
                    }
                }
            }

            snap.devices.push(NetDeviceInfo {
                path: dpath.clone(),
                iface,
                kind: if dtype == 2 { "Wi-Fi".into() } else { "Ethernet".into() },
                state_label,
                connected,
                mac,
                ipv4,
                gateway,
                dns,
            });

            if dtype == 2 {
                let active_ap = get_prop(
                    &conn,
                    NM_BUS,
                    &dpath,
                    "org.freedesktop.NetworkManager.Device.Wireless",
                    "ActiveAccessPoint",
                )
                .and_then(|v| v.str().map(|s| s.to_string()))
                .unwrap_or_default();

                if let Ok(aps_res) = call_sync(
                    &conn,
                    NM_BUS,
                    &dpath,
                    "org.freedesktop.NetworkManager.Device.Wireless",
                    "GetAllAccessPoints",
                    None,
                    2200,
                ) {
                    let aps = aps_res.child_value(0);
                    let mut seen_ssids = std::collections::HashMap::<String, usize>::new();
                    for ap_path in variant_object_paths(&aps) {
                        let Some(ssid_bytes) = get_prop(
                            &conn,
                            NM_BUS,
                            &ap_path,
                            "org.freedesktop.NetworkManager.AccessPoint",
                            "Ssid",
                        )
                        .and_then(|v| v.get::<Vec<u8>>()) else {
                            continue;
                        };
                        let ssid = String::from_utf8_lossy(&ssid_bytes).trim().to_string();
                        if ssid.is_empty() {
                            continue;
                        }
                        let strength = get_prop(
                            &conn,
                            NM_BUS,
                            &ap_path,
                            "org.freedesktop.NetworkManager.AccessPoint",
                            "Strength",
                        )
                        .and_then(|v| v.get::<u8>())
                        .unwrap_or(0);
                        let freq_mhz = get_prop(
                            &conn,
                            NM_BUS,
                            &ap_path,
                            "org.freedesktop.NetworkManager.AccessPoint",
                            "Frequency",
                        )
                        .and_then(|v| v.get::<u32>())
                        .unwrap_or(0);
                        let flags = get_prop(
                            &conn,
                            NM_BUS,
                            &ap_path,
                            "org.freedesktop.NetworkManager.AccessPoint",
                            "Flags",
                        )
                        .and_then(|v| v.get::<u32>())
                        .unwrap_or(0);
                        let wpa = get_prop(
                            &conn,
                            NM_BUS,
                            &ap_path,
                            "org.freedesktop.NetworkManager.AccessPoint",
                            "WpaFlags",
                        )
                        .and_then(|v| v.get::<u32>())
                        .unwrap_or(0);
                        let rsn = get_prop(
                            &conn,
                            NM_BUS,
                            &ap_path,
                            "org.freedesktop.NetworkManager.AccessPoint",
                            "RsnFlags",
                        )
                        .and_then(|v| v.get::<u32>())
                        .unwrap_or(0);
                        let secured = (flags & 1) != 0 || wpa != 0 || rsn != 0;
                        let active = ap_path == active_ap;

                        if let Some(&idx) = seen_ssids.get(&ssid) {
                            let existing = &mut snap.access_points[idx];
                            if active || (!existing.active && strength > existing.strength) {
                                *existing = WifiAccessPoint {
                                    path: ap_path,
                                    device_path: dpath.clone(),
                                    ssid,
                                    strength,
                                    freq_mhz,
                                    secured,
                                    active,
                                };
                            }
                        } else {
                            seen_ssids.insert(ssid.clone(), snap.access_points.len());
                            snap.access_points.push(WifiAccessPoint {
                                path: ap_path,
                                device_path: dpath.clone(),
                                ssid,
                                strength,
                                freq_mhz,
                                secured,
                                active,
                            });
                        }
                    }
                }
            }
        }
    }

    snap.access_points
        .sort_by(|a, b| b.active.cmp(&a.active).then_with(|| b.strength.cmp(&a.strength)));

    if let Ok(sc_res) = call_sync(
        &conn,
        NM_BUS,
        "/org/freedesktop/NetworkManager/Settings",
        "org.freedesktop.NetworkManager.Settings",
        "ListConnections",
        None,
        2000,
    ) {
        let arr = sc_res.child_value(0);
        for cpath in variant_object_paths(&arr) {
            if let Ok(s_res) = call_sync(
                &conn,
                NM_BUS,
                &cpath,
                "org.freedesktop.NetworkManager.Settings.Connection",
                "GetSettings",
                None,
                1500,
            ) {
                let outer = s_res.child_value(0);
                if let Some(csec) = dict_get(&outer, "connection") {
                    let id = dict_get_str(&csec, "id").unwrap_or_default();
                    let ctype = dict_get_str(&csec, "type").unwrap_or_default();
                    if !id.is_empty() {
                        snap.saved_connections.push(SavedConnection {
                            path: cpath,
                            id,
                            conn_type: ctype,
                        });
                    }
                }
            }
        }
    }

    snap
}

pub fn nm_set_wireless_enabled(enabled: bool) -> Result<(), String> {
    let conn = system_bus()?;
    set_prop(&conn, NM_BUS, NM_PATH, NM_IFACE, "WirelessEnabled", enabled.to_variant())
}

pub fn nm_request_wifi_scan() -> Result<(), String> {
    let conn = system_bus()?;
    let devs = call_sync(&conn, NM_BUS, NM_PATH, NM_IFACE, "GetDevices", None, 2000)?;
    let empty_opts = empty_dict_sv();
    let mut found = false;
    for dpath in variant_object_paths(&devs.child_value(0)) {
        let dtype = get_prop(&conn, NM_BUS, &dpath, "org.freedesktop.NetworkManager.Device", "DeviceType")
            .and_then(|v| v.get::<u32>())
            .unwrap_or(0);
        if dtype == 2 {
            found = true;
            let params = (empty_opts.clone(),).to_variant();
            let _ = call_sync(
                &conn,
                NM_BUS,
                &dpath,
                "org.freedesktop.NetworkManager.Device.Wireless",
                "RequestScan",
                Some(&params),
                3000,
            );
        }
    }
    if found {
        Ok(())
    } else {
        Err("Wi-Fi bağdaştırıcısı bulunamadı.".into())
    }
}

pub fn nm_connect_wifi(device_path: &str, ap_path: &str, ssid: &str, password: &str, secured: bool) -> Result<(), String> {
    let conn = system_bus()?;
    if ssid.is_empty() {
        return Err("SSID boş olamaz.".into());
    }

    let mut top_entries = Vec::new();
    let conn_map = glib::VariantDict::new(None);
    conn_map.insert("id", ssid);
    conn_map.insert("type", "802-11-wireless");
    top_entries.push(glib::Variant::from_dict_entry(
        &"connection".to_variant(),
        &conn_map.end(),
    ));

    let wifi_map = glib::VariantDict::new(None);
    wifi_map.insert("ssid", ssid.as_bytes());
    wifi_map.insert("mode", "infrastructure");
    top_entries.push(glib::Variant::from_dict_entry(
        &"802-11-wireless".to_variant(),
        &wifi_map.end(),
    ));

    if secured && !password.is_empty() {
        let sec_map = glib::VariantDict::new(None);
        sec_map.insert("key-mgmt", "wpa-psk");
        sec_map.insert("psk", password);
        top_entries.push(glib::Variant::from_dict_entry(
            &"802-11-wireless-security".to_variant(),
            &sec_map.end(),
        ));
    }

    let settings_arr = glib::Variant::array_from_iter_with_type(
        glib::VariantTy::new("{sa{sv}}").unwrap(),
        &top_entries,
    );
    let dev_obj = ObjectPath::try_from(device_path).map_err(|_| "Geçersiz aygıt yolu")?;
    let ap_obj = ObjectPath::try_from(ap_path).map_err(|_| "Geçersiz erişim noktası yolu")?;

    let params = (settings_arr, dev_obj, ap_obj).to_variant();
    let _ = call_sync(
        &conn,
        NM_BUS,
        NM_PATH,
        NM_IFACE,
        "AddAndActivateConnection",
        Some(&params),
        12_000,
    )?;
    Ok(())
}

pub fn nm_disconnect_device(device_path: &str) -> Result<(), String> {
    let conn = system_bus()?;
    let _ = call_sync(
        &conn,
        NM_BUS,
        device_path,
        "org.freedesktop.NetworkManager.Device",
        "Disconnect",
        None,
        5000,
    )?;
    Ok(())
}

pub fn nm_delete_connection(conn_path: &str) -> Result<(), String> {
    let conn = system_bus()?;
    let _ = call_sync(
        &conn,
        NM_BUS,
        conn_path,
        "org.freedesktop.NetworkManager.Settings.Connection",
        "Delete",
        None,
        4000,
    )?;
    Ok(())
}

/* ---------------- BlueZ D-Bus ---------------- */

#[derive(Clone, Debug)]
pub struct BluetoothDevice {
    pub path: String,
    pub address: String,
    pub name: String,
    pub paired: bool,
    pub connected: bool,
    #[allow(dead_code)]
    pub trusted: bool,
    pub battery_pct: Option<u8>,
}

#[derive(Clone, Debug, Default)]
pub struct BluetoothSnapshot {
    pub available: bool,
    pub error: Option<String>,
    pub adapter_path: Option<String>,
    pub powered: bool,
    pub discoverable: bool,
    pub discovering: bool,
    pub devices: Vec<BluetoothDevice>,
}

const BLUEZ_BUS: &str = "org.bluez";

pub fn bluez_get_snapshot() -> BluetoothSnapshot {
    let mut snap = BluetoothSnapshot::default();
    let conn = match system_bus() {
        Ok(c) => c,
        Err(e) => {
            snap.error = Some(e);
            return snap;
        }
    };
    let res = match call_sync(
        &conn,
        BLUEZ_BUS,
        "/",
        "org.freedesktop.DBus.ObjectManager",
        "GetManagedObjects",
        None,
        2500,
    ) {
        Ok(v) => v,
        Err(e) => {
            snap.error = Some(format!("BlueZ yanıt vermiyor: {e}"));
            return snap;
        }
    };

    snap.available = true;
    let objs = res.child_value(0);
    for i in 0..objs.n_children() {
        let entry = objs.child_value(i);
        if entry.n_children() < 2 {
            continue;
        }
        let path = entry.child_value(0).str().unwrap_or("").to_string();
        let ifaces = entry.child_value(1);

        if let Some(ad) = dict_get(&ifaces, "org.bluez.Adapter1") {
            if snap.adapter_path.is_none() {
                snap.adapter_path = Some(path.clone());
                snap.powered = dict_get_bool(&ad, "Powered").unwrap_or(false);
                snap.discoverable = dict_get_bool(&ad, "Discoverable").unwrap_or(false);
                snap.discovering = dict_get_bool(&ad, "Discovering").unwrap_or(false);
            }
        }

        if let Some(dev) = dict_get(&ifaces, "org.bluez.Device1") {
            let addr = dict_get_str(&dev, "Address").unwrap_or_default();
            let name = dict_get_str(&dev, "Alias")
                .or_else(|| dict_get_str(&dev, "Name"))
                .unwrap_or_else(|| addr.clone());
            let paired = dict_get_bool(&dev, "Paired").unwrap_or(false);
            let connected = dict_get_bool(&dev, "Connected").unwrap_or(false);
            let trusted = dict_get_bool(&dev, "Trusted").unwrap_or(false);
            let battery_pct = dict_get(&ifaces, "org.bluez.Battery1")
                .and_then(|b| dict_get_u8(&b, "Percentage"));

            snap.devices.push(BluetoothDevice {
                path,
                address: addr,
                name,
                paired,
                connected,
                trusted,
                battery_pct,
            });
        }
    }

    snap.devices.sort_by(|a, b| {
        b.connected
            .cmp(&a.connected)
            .then_with(|| b.paired.cmp(&a.paired))
            .then_with(|| a.name.cmp(&b.name))
    });
    snap
}

pub fn bluez_set_adapter_bool(adapter_path: &str, prop: &str, val: bool) -> Result<(), String> {
    let conn = system_bus()?;
    set_prop(&conn, BLUEZ_BUS, adapter_path, "org.bluez.Adapter1", prop, val.to_variant())
}

pub fn bluez_set_discovery(adapter_path: &str, start: bool) -> Result<(), String> {
    let conn = system_bus()?;
    let method = if start { "StartDiscovery" } else { "StopDiscovery" };
    let _ = call_sync(&conn, BLUEZ_BUS, adapter_path, "org.bluez.Adapter1", method, None, 3500)?;
    Ok(())
}

pub fn bluez_device_action(device_path: &str, action: &str) -> Result<(), String> {
    let conn = system_bus()?;
    match action {
        "pair" => {
            let _ = call_sync(&conn, BLUEZ_BUS, device_path, "org.bluez.Device1", "Pair", None, 15_000)?;
            Ok(())
        }
        "connect" => {
            let _ = call_sync(&conn, BLUEZ_BUS, device_path, "org.bluez.Device1", "Connect", None, 12_000)?;
            Ok(())
        }
        "disconnect" => {
            let _ = call_sync(&conn, BLUEZ_BUS, device_path, "org.bluez.Device1", "Disconnect", None, 6000)?;
            Ok(())
        }
        "trust" => set_prop(&conn, BLUEZ_BUS, device_path, "org.bluez.Device1", "Trusted", true.to_variant()),
        "untrust" => set_prop(&conn, BLUEZ_BUS, device_path, "org.bluez.Device1", "Trusted", false.to_variant()),
        "remove" => {
            let snap = bluez_get_snapshot();
            let adapter = snap.adapter_path.ok_or_else(|| "Bluetooth bağdaştırıcısı yok.".to_string())?;
            let dev_obj = ObjectPath::try_from(device_path).map_err(|_| "Geçersiz cihaz yolu")?;
            let params = (dev_obj,).to_variant();
            let _ = call_sync(&conn, BLUEZ_BUS, &adapter, "org.bluez.Adapter1", "RemoveDevice", Some(&params), 5000)?;
            Ok(())
        }
        _ => Err("Bilinmeyen Bluetooth eylemi".into()),
    }
}

/* ---------------- UDisks2 D-Bus (Dual-Boot NTFS & Removable Drives) ---------------- */

#[derive(Clone, Debug)]
pub struct UdisksPartition {
    pub object_path: String,
    pub device: String,
    pub drive_path: String,
    pub label: String,
    pub fstype: String,
    pub size_bytes: u64,
    pub mountpoints: Vec<String>,
    pub is_windows_ntfs: bool,
    pub removable: bool,
}

const UDISKS_BUS: &str = "org.freedesktop.UDisks2";

pub fn udisks_list_partitions() -> Vec<UdisksPartition> {
    let Ok(conn) = system_bus() else {
        return Vec::new();
    };
    let Ok(res) = call_sync(
        &conn,
        UDISKS_BUS,
        "/org/freedesktop/UDisks2",
        "org.freedesktop.DBus.ObjectManager",
        "GetManagedObjects",
        None,
        2500,
    ) else {
        return Vec::new();
    };

    let objs = res.child_value(0);
    let mut drive_removable = std::collections::HashMap::<String, bool>::new();
    for i in 0..objs.n_children() {
        let entry = objs.child_value(i);
        let path = entry.child_value(0).str().unwrap_or("").to_string();
        let ifaces = entry.child_value(1);
        if let Some(drv) = dict_get(&ifaces, "org.freedesktop.UDisks2.Drive") {
            let rem = dict_get_bool(&drv, "Removable").unwrap_or(false)
                || dict_get_bool(&drv, "MediaRemovable").unwrap_or(false);
            drive_removable.insert(path, rem);
        }
    }

    let mut out = Vec::new();
    for i in 0..objs.n_children() {
        let entry = objs.child_value(i);
        let path = entry.child_value(0).str().unwrap_or("").to_string();
        let ifaces = entry.child_value(1);
        let Some(blk) = dict_get(&ifaces, "org.freedesktop.UDisks2.Block") else {
            continue;
        };
        let Some(fs_iface) = dict_get(&ifaces, "org.freedesktop.UDisks2.Filesystem") else {
            continue;
        };
        let fstype = dict_get_str(&blk, "IdType").unwrap_or_default();
        if fstype.is_empty() {
            continue;
        }
        let dev_bytes = dict_get_bytes(&blk, "Device").unwrap_or_default();
        let device = String::from_utf8_lossy(&dev_bytes)
            .trim_end_matches('\0')
            .to_string();
        let label = dict_get_str(&blk, "IdLabel").unwrap_or_default();
        let drive_path = dict_get_str(&blk, "Drive").unwrap_or_default();
        let size_bytes = dict_get(&blk, "Size")
            .and_then(|v| v.get::<u64>())
            .unwrap_or(0);
        let removable = drive_removable.get(&drive_path).copied().unwrap_or(false);

        let mut mountpoints = Vec::new();
        if let Some(mps) = dict_get(&fs_iface, "MountPoints") {
            for mi in 0..mps.n_children() {
                let raw = mps.child_value(mi);
                if let Some(bs) = raw.get::<Vec<u8>>() {
                    let s = String::from_utf8_lossy(&bs).trim_end_matches('\0').to_string();
                    if !s.is_empty() {
                        mountpoints.push(s);
                    }
                }
            }
        }

        let is_windows_ntfs = fstype.eq_ignore_ascii_case("ntfs")
            || label.to_lowercase().contains("windows");

        if is_windows_ntfs || removable {
            out.push(UdisksPartition {
                object_path: path,
                device,
                drive_path,
                label: if label.is_empty() {
                    if is_windows_ntfs { "Windows (NTFS)".into() } else { "Harici Birim".into() }
                } else {
                    label
                },
                fstype,
                size_bytes,
                mountpoints,
                is_windows_ntfs,
                removable,
            });
        }
    }
    out.sort_by(|a, b| b.is_windows_ntfs.cmp(&a.is_windows_ntfs).then_with(|| a.device.cmp(&b.device)));
    out
}

pub fn udisks_mount(object_path: &str) -> Result<String, String> {
    let conn = system_bus()?;
    let opts = empty_dict_sv();
    let params = (opts,).to_variant();
    let res = call_sync(
        &conn,
        UDISKS_BUS,
        object_path,
        "org.freedesktop.UDisks2.Filesystem",
        "Mount",
        Some(&params),
        12_000,
    )?;
    Ok(res
        .child_value(0)
        .str()
        .unwrap_or("Bağlandı")
        .to_string())
}

pub fn udisks_unmount(object_path: &str) -> Result<(), String> {
    let conn = system_bus()?;
    let opts = empty_dict_sv();
    let params = (opts,).to_variant();
    let _ = call_sync(
        &conn,
        UDISKS_BUS,
        object_path,
        "org.freedesktop.UDisks2.Filesystem",
        "Unmount",
        Some(&params),
        8000,
    )?;
    Ok(())
}

pub fn udisks_power_off(drive_path: &str) -> Result<(), String> {
    let conn = system_bus()?;
    let opts = empty_dict_sv();
    let params = (opts,).to_variant();
    let _ = call_sync(
        &conn,
        UDISKS_BUS,
        drive_path,
        "org.freedesktop.UDisks2.Drive",
        "PowerOff",
        Some(&params),
        8000,
    )?;
    Ok(())
}

/* ---------------- systemd timedate1 & hostname1 & login1 ---------------- */

#[derive(Clone, Debug, Default)]
pub struct TimedateInfo {
    pub timezone: String,
    pub ntp: bool,
    pub local_rtc: bool,
    pub available: bool,
}

pub fn timedate_get() -> TimedateInfo {
    let mut info = TimedateInfo {
        timezone: fs::read_to_string("/etc/timezone")
            .ok()
            .map(|s| s.trim().to_string())
            .unwrap_or_else(|| "Europe/Istanbul".into()),
        ntp: true,
        local_rtc: false,
        available: false,
    };
    let Ok(conn) = system_bus() else {
        return info;
    };
    if let Some(tz) = get_prop(
        &conn,
        "org.freedesktop.timedate1",
        "/org/freedesktop/timedate1",
        "org.freedesktop.timedate1",
        "Timezone",
    )
    .and_then(|v| v.str().map(|s| s.to_string()))
    {
        info.timezone = tz;
        info.available = true;
    }
    if let Some(ntp) = get_prop(
        &conn,
        "org.freedesktop.timedate1",
        "/org/freedesktop/timedate1",
        "org.freedesktop.timedate1",
        "NTP",
    )
    .and_then(|v| v.get::<bool>())
    {
        info.ntp = ntp;
    }
    if let Some(rtc) = get_prop(
        &conn,
        "org.freedesktop.timedate1",
        "/org/freedesktop/timedate1",
        "org.freedesktop.timedate1",
        "LocalRTC",
    )
    .and_then(|v| v.get::<bool>())
    {
        info.local_rtc = rtc;
    }
    info
}

pub fn timedate_set_timezone(tz: &str) -> Result<(), String> {
    let conn = system_bus()?;
    let params = (tz, true).to_variant();
    let _ = call_sync(
        &conn,
        "org.freedesktop.timedate1",
        "/org/freedesktop/timedate1",
        "org.freedesktop.timedate1",
        "SetTimezone",
        Some(&params),
        6000,
    )?;
    Ok(())
}

pub fn timedate_set_ntp(enabled: bool) -> Result<(), String> {
    let conn = system_bus()?;
    let params = (enabled, true).to_variant();
    let _ = call_sync(
        &conn,
        "org.freedesktop.timedate1",
        "/org/freedesktop/timedate1",
        "org.freedesktop.timedate1",
        "SetNTP",
        Some(&params),
        6000,
    )?;
    Ok(())
}

pub fn timedate_set_local_rtc(local: bool) -> Result<(), String> {
    let conn = system_bus()?;
    let params = (local, false, true).to_variant();
    let _ = call_sync(
        &conn,
        "org.freedesktop.timedate1",
        "/org/freedesktop/timedate1",
        "org.freedesktop.timedate1",
        "SetLocalRTC",
        Some(&params),
        6000,
    )?;
    Ok(())
}

#[derive(Clone, Debug, Default)]
pub struct HostnameInfo {
    pub static_name: String,
    pub pretty_name: String,
    pub chassis: String,
    pub available: bool,
}

pub fn hostname_get() -> HostnameInfo {
    let mut info = HostnameInfo {
        static_name: crate::ffi::uname_info().nodename,
        pretty_name: String::new(),
        chassis: "laptop".into(),
        available: false,
    };
    let Ok(conn) = system_bus() else {
        return info;
    };
    if let Some(s) = get_prop(
        &conn,
        "org.freedesktop.hostname1",
        "/org/freedesktop/hostname1",
        "org.freedesktop.hostname1",
        "StaticHostname",
    )
    .and_then(|v| v.str().map(|x| x.to_string()))
    {
        info.static_name = s;
        info.available = true;
    }
    if let Some(p) = get_prop(
        &conn,
        "org.freedesktop.hostname1",
        "/org/freedesktop/hostname1",
        "org.freedesktop.hostname1",
        "PrettyHostname",
    )
    .and_then(|v| v.str().map(|x| x.to_string()))
    {
        info.pretty_name = p;
    }
    if let Some(c) = get_prop(
        &conn,
        "org.freedesktop.hostname1",
        "/org/freedesktop/hostname1",
        "org.freedesktop.hostname1",
        "Chassis",
    )
    .and_then(|v| v.str().map(|x| x.to_string()))
    {
        info.chassis = c;
    }
    info
}

pub fn validate_hostname(host: &str) -> Result<String, String> {
    let trimmed = host.trim();
    if trimmed.is_empty() || trimmed.len() > 63 {
        return Err("Bilgisayar adı 1–63 karakter arasında olmalıdır.".into());
    }
    if trimmed.starts_with('-') || trimmed.ends_with('-') {
        return Err("Bilgisayar adı tire (-) ile başlayamaz veya bitemez.".into());
    }
    if !trimmed
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '-')
    {
        return Err("Bilgisayar adı yalnızca ASCII harf, rakam ve tire içerebilir.".into());
    }
    Ok(trimmed.to_lowercase())
}

pub fn hostname_set(name: &str) -> Result<(), String> {
    let valid = validate_hostname(name)?;
    let conn = system_bus()?;
    let p1 = (valid.as_str(), true).to_variant();
    let _ = call_sync(
        &conn,
        "org.freedesktop.hostname1",
        "/org/freedesktop/hostname1",
        "org.freedesktop.hostname1",
        "SetStaticHostname",
        Some(&p1),
        6000,
    )?;
    let p2 = (name.trim(), true).to_variant();
    let _ = call_sync(
        &conn,
        "org.freedesktop.hostname1",
        "/org/freedesktop/hostname1",
        "org.freedesktop.hostname1",
        "SetPrettyHostname",
        Some(&p2),
        6000,
    );
    Ok(())
}

#[allow(dead_code)]
pub fn login1_suspend() -> Result<(), String> {
    let conn = system_bus()?;
    let params = (true,).to_variant();
    let _ = call_sync(
        &conn,
        "org.freedesktop.login1",
        "/org/freedesktop/login1",
        "org.freedesktop.login1.Manager",
        "Suspend",
        Some(&params),
        5000,
    )?;
    Ok(())
}

pub fn upower_battery_eta_mins() -> (Option<u64>, Option<u64>) {
    let Ok(conn) = system_bus() else {
        return (None, None);
    };
    let path = "/org/freedesktop/UPower/devices/DisplayDevice";
    let t_empty = get_prop(&conn, "org.freedesktop.UPower", path, "org.freedesktop.UPower.Device", "TimeToEmpty")
        .and_then(|v| v.get::<i64>())
        .filter(|&s| s > 0)
        .map(|s| (s / 60) as u64);
    let t_full = get_prop(&conn, "org.freedesktop.UPower", path, "org.freedesktop.UPower.Device", "TimeToFull")
        .and_then(|v| v.get::<i64>())
        .filter(|&s| s > 0)
        .map(|s| (s / 60) as u64);
    (t_empty, t_full)
}

/* ---------------- Accounts & /etc/passwd fallback ---------------- */

#[allow(dead_code)]
#[derive(Clone, Debug)]
pub struct LocalUserInfo {
    pub username: String,
    pub real_name: String,
    pub uid: u32,
    pub home: String,
    pub shell: String,
    pub is_admin: bool,
}

pub fn list_local_users() -> Vec<LocalUserInfo> {
    let mut admin_users = std::collections::HashSet::new();
    if let Ok(grp) = fs::read_to_string("/etc/group") {
        for line in grp.lines() {
            let parts: Vec<&str> = line.split(':').collect();
            if parts.len() >= 4 && (parts[0] == "wheel" || parts[0] == "sudo") {
                for u in parts[3].split(',').filter(|s| !s.is_empty()) {
                    admin_users.insert(u.to_string());
                }
            }
        }
    }

    let mut out = Vec::new();
    if let Ok(passwd) = fs::read_to_string("/etc/passwd") {
        for line in passwd.lines() {
            let parts: Vec<&str> = line.split(':').collect();
            if parts.len() < 7 {
                continue;
            }
            let Ok(uid) = parts[2].parse::<u32>() else {
                continue;
            };
            if !(1000..60_000).contains(&uid) {
                continue;
            }
            let uname = parts[0].to_string();
            let gecos = parts[4].split(',').next().unwrap_or("").trim();
            let real_name = if gecos.is_empty() {
                uname.clone()
            } else {
                gecos.to_string()
            };
            out.push(LocalUserInfo {
                is_admin: admin_users.contains(&uname) || uid == 0,
                username: uname,
                real_name,
                uid,
                home: parts[5].to_string(),
                shell: parts[6].to_string(),
            });
        }
    }
    out
}
