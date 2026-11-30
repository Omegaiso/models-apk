//! Parser de notificaciones Android a partir de `dumpsys notification`.
//!
//! Vive en el motor (sin D-Bus) para que el daemon y la CLI compartan el mismo
//! análisis. El daemon se encarga de publicarlas en el escritorio.

use std::hash::{Hash, Hasher};

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AndroidNotification {
    pub key: String,
    pub package: String,
    pub id: i64,
    pub tag: Option<String>,
    pub user: String,
    pub title: String,
    pub text: String,
    pub when: i64,
    pub flags: u32,
    pub ongoing: bool,
    pub fingerprint: u64,
}

#[derive(Debug, Clone)]
struct Header {
    package: String,
    id: i64,
    tag: Option<String>,
    user: String,
    key: String,
    flags: u32,
}

#[derive(Debug)]
struct Builder {
    header: Header,
    title: String,
    text: String,
    big_text: String,
    sub_text: String,
    when: i64,
}

impl Builder {
    fn finish(self) -> Option<AndroidNotification> {
        let title = self.title.trim().to_string();
        let mut text = self.text.trim().to_string();
        if text.is_empty() {
            text = self.big_text.trim().to_string();
        }
        if text.is_empty() {
            text = self.sub_text.trim().to_string();
        }
        if title.is_empty() && text.is_empty() {
            return None;
        }
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        self.header.key.hash(&mut hasher);
        title.hash(&mut hasher);
        text.hash(&mut hasher);
        self.when.hash(&mut hasher);
        self.header.flags.hash(&mut hasher);
        Some(AndroidNotification {
            key: self.header.key,
            package: self.header.package,
            id: self.header.id,
            tag: self.header.tag,
            user: self.header.user,
            title,
            text,
            when: self.when,
            flags: self.header.flags,
            ongoing: self.header.flags & 0x2 != 0,
            fingerprint: hasher.finish(),
        })
    }
}

/// Parsea la salida de `dumpsys notification --noredact`.
///
/// Se queda solo con el bloque `notification=` (el `publicNotification=` puede
/// llevar el texto redactado) y descarta registros sin título ni texto.
pub fn parse_dumpsys(output: &str) -> Vec<AndroidNotification> {
    let mut result = Vec::new();
    let mut current: Option<Builder> = None;
    let mut in_private = false;

    for line in output.lines() {
        if line.trim_start().starts_with("NotificationRecord(") {
            if let Some(builder) = current.take()
                && let Some(notification) = builder.finish()
            {
                result.push(notification);
            }
            current = parse_header(line).map(|header| Builder {
                header,
                title: String::new(),
                text: String::new(),
                big_text: String::new(),
                sub_text: String::new(),
                when: 0,
            });
            in_private = false;
            continue;
        }

        let Some(builder) = current.as_mut() else {
            continue;
        };
        let trimmed = line.trim();
        if trimmed == "notification=" {
            in_private = true;
            continue;
        }
        if trimmed == "publicNotification=" {
            in_private = false;
            continue;
        }
        if trimmed.starts_with("stats=") || trimmed.starts_with("mContactAffinity=") {
            in_private = false;
            continue;
        }
        if !in_private {
            continue;
        }
        let Some((key, value)) = trimmed.split_once('=') else {
            continue;
        };
        match key {
            "when" => {
                if let Ok(value) = value.trim().parse::<i64>() {
                    builder.when = value;
                }
            }
            "android.title" => {
                if let Some(value) = parse_string_value(value) {
                    builder.title = value;
                }
            }
            "android.text" => {
                if let Some(value) = parse_string_value(value) {
                    builder.text = value;
                }
            }
            "android.bigText" => {
                if let Some(value) = parse_string_value(value) {
                    builder.big_text = value;
                }
            }
            "android.subText" => {
                if let Some(value) = parse_string_value(value) {
                    builder.sub_text = value;
                }
            }
            _ => {}
        }
    }

    if let Some(builder) = current
        && let Some(notification) = builder.finish()
    {
        result.push(notification);
    }
    result
}

fn parse_header(line: &str) -> Option<Header> {
    let start = line.find("NotificationRecord(")?;
    let rest = &line[start..];
    let package = field_value(rest, "pkg=")?;
    let id = field_value(rest, "id=")?.parse::<i64>().ok()?;
    let tag = field_value(rest, "tag=")?;
    let key = field_value(rest, "key=")?
        .split(':')
        .next()?
        .trim()
        .to_string();
    let mut parts = key.split('|');
    let _uid = parts.next()?;
    let key_package = parts.next()?.to_string();
    let _id = parts.next()?;
    let key_tag = parts.next()?;
    let user = parts.next()?.to_string();
    let flags = field_value(rest, "flags=0x")
        .and_then(|value| {
            let hex = value
                .chars()
                .take_while(|character| character.is_ascii_hexdigit())
                .collect::<String>();
            u32::from_str_radix(&hex, 16).ok()
        })
        .unwrap_or(0);
    let tag = (tag != "null").then(|| tag.to_string());
    let key_tag = (key_tag != "null").then(|| key_tag.to_string());
    Some(Header {
        package: if key_package.is_empty() {
            package.to_string()
        } else {
            key_package
        },
        id,
        tag: key_tag.or(tag),
        user,
        key,
        flags,
    })
}

fn field_value<'a>(line: &'a str, name: &str) -> Option<&'a str> {
    let (_, rest) = line.split_once(name)?;
    rest.split_whitespace().next()
}

fn parse_string_value(value: &str) -> Option<String> {
    let value = value.trim();
    if value == "null" {
        return None;
    }
    let text = if let (Some(start), Some(end)) = (value.find('('), value.rfind(')')) {
        if end > start {
            value[start + 1..end].trim()
        } else {
            value
        }
    } else {
        value
    };
    if text.is_empty() || text == "null" {
        None
    } else {
        Some(text.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"
    NotificationRecord(0x0d9e5691: pkg=com.android.shell user=UserHandle{0} id=2020 tag=apkstart-test importance=3 key=0|com.android.shell|2020|apkstart-test|2000: Notification(channel=shell_cmd shortcut=null contentView=null vibrate=null sound=null defaults=0x0 flags=0x2 color=0x00000000 vis=PRIVATE))
      flags=0x2
      key=0|com.android.shell|2020|apkstart-test|2000
      notification=
            when=1796068174303
            vis=0
            extras={
                android.title=String (Prueba (ApkStart))
                android.text=String (Hola desde Android; notificación de prueba.)
                android.bigText=null
            }
      publicNotification=
            extras={
                android.title=String (REDACTADO)
            }
    NotificationRecord(0x0240c9ca: pkg=android user=UserHandle{-1} id=19 tag=null importance=2 key=-1|android|19|null|1000: Notification(channel=PHYSICAL_KEYBOARD shortcut=null contentView=null vibrate=null sound=null defaults=0x0 flags=0x810 color=0x00000000 vis=PRIVATE))
      flags=0x810
      notification=
            when=1796066838927
            extras={
                android.title=String (Configure physical keyboards)
                android.text=String (Tap to select language and layout)
            }
"#;

    #[test]
    fn parses_title_text_and_flags() {
        let notifications = parse_dumpsys(SAMPLE);
        assert_eq!(notifications.len(), 2);
        assert_eq!(notifications[0].package, "com.android.shell");
        assert_eq!(notifications[0].id, 2020);
        assert_eq!(notifications[0].tag.as_deref(), Some("apkstart-test"));
        assert_eq!(notifications[0].user, "2000");
        assert_eq!(notifications[0].title, "Prueba (ApkStart)");
        assert_eq!(
            notifications[0].text,
            "Hola desde Android; notificación de prueba."
        );
        assert!(notifications[0].ongoing);
        assert_eq!(notifications[1].tag, None);
    }

    #[test]
    fn ignores_public_redacted_text() {
        let notifications = parse_dumpsys(SAMPLE);
        assert!(!notifications[0].title.contains("REDACTADO"));
    }

    #[test]
    fn parses_string_values_with_parentheses() {
        assert_eq!(
            parse_string_value("String (a (b) c)").as_deref(),
            Some("a (b) c")
        );
        assert_eq!(parse_string_value("String (null)"), None);
        assert_eq!(parse_string_value("null"), None);
    }

    #[test]
    fn tells_ongoing_from_flags() {
        let notifications = parse_dumpsys(SAMPLE);
        assert!(notifications[0].ongoing);
        assert!(!notifications[1].ongoing);
    }
}
