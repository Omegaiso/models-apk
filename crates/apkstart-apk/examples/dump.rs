use std::path::PathBuf;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = std::env::args()
        .nth(1)
        .map(PathBuf::from)
        .ok_or("uso: dump <archivo.apk> <recurso>")?;
    let resource = std::env::args().nth(2).ok_or("falta el recurso")?;
    let apk = apk_info::Apk::new(&path)?;
    let (xml, _) = apk.read(&resource)?;
    let (arsc_bytes, _) = apk.read("resources.arsc")?;
    let mut arsc_slice = arsc_bytes.as_slice();
    let arsc = apk_info::ARSC::new(&mut arsc_slice)?;
    let mut xml_slice = xml.as_slice();
    let axml = apk_info::AXML::new(&mut xml_slice, Some(&arsc))?;
    println!("{}", axml.get_xml_string());
    if let Some(name) = std::env::args().nth(3) {
        println!(
            "resolved {name} = {:?}",
            arsc.get_resource_value_by_name(&name)
        );
    }
    Ok(())
}
