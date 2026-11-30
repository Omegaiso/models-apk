//! Descubrimiento de dispositivos USB del host para `-usb-passthrough`.
//!
//! El emulador oficial acepta `-usb-passthrough
//! vendorid=VID,productid=PID[,hostbus=BUS,hostport=PORT]`. Leemos la
//! información de `/sys/bus/usb/devices`; no hace falta `lsusb` ni udev.

use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UsbHostDevice {
    pub vendor_id: String,
    pub product_id: String,
    /// Número de bus del host (`busnum`).
    pub bus: String,
    /// Ruta de puertos dentro del bus (`devpath`), por ejemplo `1.4.1.4`.
    pub port: String,
    pub label: String,
    pub manufacturer: Option<String>,
    pub product: Option<String>,
    pub serial: Option<String>,
}

impl UsbHostDevice {
    pub fn id(&self) -> String {
        format!("{}:{}", self.vendor_id, self.product_id)
    }

    pub fn emulator_arg(&self) -> String {
        format!(
            "vendorid={},productid={},hostbus={},hostport={}",
            self.vendor_id, self.product_id, self.bus, self.port
        )
    }
}

/// Lista los dispositivos USB físicos del host.
pub fn list_host_devices() -> Result<Vec<UsbHostDevice>, String> {
    list_host_devices_in(Path::new("/sys/bus/usb/devices"))
}

fn list_host_devices_in(root: &Path) -> Result<Vec<UsbHostDevice>, String> {
    let entries = fs::read_dir(root)
        .map_err(|error| format!("no se pudo leer {}: {error}", root.display()))?;
    let mut devices = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|error| error.to_string())?;
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        if let Some(device) = read_device(&path) {
            devices.push(device);
        }
    }
    devices.sort_by(|a, b| {
        (&a.bus, &a.port, &a.vendor_id, &a.product_id).cmp(&(
            &b.bus,
            &b.port,
            &b.vendor_id,
            &b.product_id,
        ))
    });
    Ok(devices)
}

fn read_device(path: &Path) -> Option<UsbHostDevice> {
    let vendor_id = read_attr(path, "idVendor")?;
    let product_id = read_attr(path, "idProduct")?;
    let bus = read_attr(path, "busnum")?;
    let port = read_attr(path, "devpath")?;
    let product = read_attr(path, "product");
    let manufacturer = read_attr(path, "manufacturer");
    let serial = read_attr(path, "serial");
    let label = match (&manufacturer, &product) {
        (Some(manufacturer), Some(product)) => format!("{manufacturer} {product}"),
        (None, Some(product)) => product.clone(),
        (Some(manufacturer), None) => manufacturer.clone(),
        (None, None) => format!("USB {vendor_id}:{product_id}"),
    };
    Some(UsbHostDevice {
        vendor_id,
        product_id,
        bus,
        port,
        label,
        manufacturer,
        product,
        serial,
    })
}

fn read_attr(path: &Path, name: &str) -> Option<String> {
    let value = fs::read_to_string(path.join(name)).ok()?;
    let value = value.trim();
    if value.is_empty() {
        None
    } else {
        Some(value.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(path: &Path, name: &str, value: &str) {
        fs::write(path.join(name), value).unwrap();
    }

    #[test]
    fn reads_sysfs_device_attributes() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), "idVendor", "2dc8\n");
        write(dir.path(), "idProduct", "310a\n");
        write(dir.path(), "busnum", "6\n");
        write(dir.path(), "devpath", "1.4.1.4\n");
        write(dir.path(), "manufacturer", "8BitDo\n");
        write(dir.path(), "product", "Ultimate 2C\n");
        write(dir.path(), "serial", "ABC123\n");

        let device = read_device(dir.path()).unwrap();
        assert_eq!(device.id(), "2dc8:310a");
        assert_eq!(device.bus, "6");
        assert_eq!(device.port, "1.4.1.4");
        assert_eq!(device.label, "8BitDo Ultimate 2C");
        assert_eq!(
            device.emulator_arg(),
            "vendorid=2dc8,productid=310a,hostbus=6,hostport=1.4.1.4"
        );
    }

    #[test]
    fn skips_directories_without_ids() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), "devpath", "1");
        assert!(read_device(dir.path()).is_none());
    }
}
