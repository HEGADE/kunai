// Reading and writing the XML form of a launchd property list: enough of it
// for a service definition (dict, array, string, bool, number), and no more.
//
// A binary plist is turned into this form by `plutil -convert xml1` before it
// gets here (system.rs), so only one shape has to be understood, and that
// shape can be tested here with no Mac.

use std::fmt::Write as _;

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    String(String),
    Bool(bool),
    Integer(i64),
    Real(f64),
    Array(Vec<Value>),
    /// In file order, which a launchd file never relies on but a test can.
    Dict(Vec<(String, Value)>),
    /// `<data>` and `<date>`, kept as their text.
    Other(String),
}

impl Value {
    pub fn get(&self, key: &str) -> Option<&Value> {
        match self {
            Value::Dict(kv) => kv.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Value::String(s) => Some(s),
            _ => None,
        }
    }

    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Value::Bool(b) => Some(*b),
            _ => None,
        }
    }

    pub fn as_array(&self) -> Option<&[Value]> {
        match self {
            Value::Array(a) => Some(a),
            _ => None,
        }
    }

    pub fn as_dict(&self) -> Option<&[(String, Value)]> {
        match self {
            Value::Dict(kv) => Some(kv),
            _ => None,
        }
    }
}

/// Parses an XML property list into its one top-level value.
pub fn parse(xml: &str) -> Result<Value, String> {
    let mut p = Parser { s: xml, i: 0 };
    loop {
        p.skip_space();
        if p.rest().starts_with("<?") {
            p.skip_past("?>")?;
        } else if p.rest().starts_with("<!--") {
            p.skip_past("-->")?;
        } else if p.rest().starts_with("<!") {
            p.skip_past(">")?;
        } else {
            break;
        }
    }
    let (name, empty) = p.open_tag()?;
    if name != "plist" {
        return Err(format!("not a property list (starts with <{name}>)"));
    }
    if empty {
        return Err("an empty property list".into());
    }
    let v = p.value()?;
    p.close_tag("plist")?;
    Ok(v)
}

struct Parser<'a> {
    s: &'a str,
    i: usize,
}

impl<'a> Parser<'a> {
    fn rest(&self) -> &'a str {
        &self.s[self.i..]
    }

    fn skip_space(&mut self) {
        let r = self.rest();
        self.i += r.len() - r.trim_start().len();
    }

    fn skip_past(&mut self, end: &str) -> Result<(), String> {
        match self.rest().find(end) {
            Some(n) => {
                self.i += n + end.len();
                Ok(())
            }
            None => Err(format!("unterminated, looking for {end}")),
        }
    }

    /// Whitespace and comments between elements.
    fn skip_filler(&mut self) -> Result<(), String> {
        loop {
            self.skip_space();
            if self.rest().starts_with("<!--") {
                self.skip_past("-->")?;
            } else {
                return Ok(());
            }
        }
    }

    /// `<name attrs>` or `<name/>`: the name, and whether it closed itself.
    fn open_tag(&mut self) -> Result<(String, bool), String> {
        self.skip_filler()?;
        let r = self.rest();
        if !r.starts_with('<') || r.starts_with("</") {
            return Err(format!("expected an element at {}", snippet(r)));
        }
        let end = r.find('>').ok_or("unterminated tag")?;
        let inner = &r[1..end];
        let empty = inner.ends_with('/');
        let inner = inner.trim_end_matches('/');
        let name = inner.split_whitespace().next().unwrap_or("").to_string();
        self.i += end + 1;
        Ok((name, empty))
    }

    fn close_tag(&mut self, name: &str) -> Result<(), String> {
        self.skip_filler()?;
        let want = format!("</{name}>");
        if self.rest().starts_with(&want) {
            self.i += want.len();
            Ok(())
        } else {
            Err(format!("expected {want} at {}", snippet(self.rest())))
        }
    }

    /// Text up to `</name>`, entities decoded.
    fn text(&mut self, name: &str) -> Result<String, String> {
        let want = format!("</{name}>");
        let n = self.rest().find(&want).ok_or_else(|| format!("unterminated <{name}>"))?;
        let raw = &self.rest()[..n];
        self.i += n + want.len();
        decode(raw)
    }

    fn value(&mut self) -> Result<Value, String> {
        let (name, empty) = self.open_tag()?;
        match name.as_str() {
            "true" | "false" => {
                if !empty {
                    self.close_tag(&name)?;
                }
                Ok(Value::Bool(name == "true"))
            }
            "string" if empty => Ok(Value::String(String::new())),
            "string" => Ok(Value::String(self.text("string")?)),
            "integer" => {
                let t = self.text("integer")?;
                t.trim().parse().map(Value::Integer).map_err(|_| format!("not an integer: {t}"))
            }
            "real" => {
                let t = self.text("real")?;
                t.trim().parse().map(Value::Real).map_err(|_| format!("not a number: {t}"))
            }
            "data" | "date" if empty => Ok(Value::Other(String::new())),
            "data" | "date" => Ok(Value::Other(self.text(&name)?.trim().to_string())),
            "array" if empty => Ok(Value::Array(Vec::new())),
            "array" => {
                let mut out = Vec::new();
                loop {
                    self.skip_filler()?;
                    if self.rest().starts_with("</array>") {
                        self.i += "</array>".len();
                        return Ok(Value::Array(out));
                    }
                    out.push(self.value()?);
                }
            }
            "dict" if empty => Ok(Value::Dict(Vec::new())),
            "dict" => {
                let mut out = Vec::new();
                loop {
                    self.skip_filler()?;
                    if self.rest().starts_with("</dict>") {
                        self.i += "</dict>".len();
                        return Ok(Value::Dict(out));
                    }
                    let (k, kempty) = self.open_tag()?;
                    if k != "key" {
                        return Err(format!("expected <key> in a dict, found <{k}>"));
                    }
                    let key = if kempty { String::new() } else { self.text("key")? };
                    out.push((key, self.value()?));
                }
            }
            other => Err(format!("unknown element <{other}>")),
        }
    }
}

fn snippet(s: &str) -> String {
    s.chars().take(24).collect()
}

/// XML's five named entities and numeric references.
fn decode(raw: &str) -> Result<String, String> {
    let mut out = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(n) = rest.find('&') {
        out.push_str(&rest[..n]);
        rest = &rest[n..];
        let end = rest.find(';').ok_or("an unterminated entity")?;
        let ent = &rest[1..end];
        match ent {
            "amp" => out.push('&'),
            "lt" => out.push('<'),
            "gt" => out.push('>'),
            "quot" => out.push('"'),
            "apos" => out.push('\''),
            _ => {
                let code = if let Some(h) = ent.strip_prefix("#x").or_else(|| ent.strip_prefix("#X")) {
                    u32::from_str_radix(h, 16).ok()
                } else if let Some(d) = ent.strip_prefix('#') {
                    d.parse().ok()
                } else {
                    None
                };
                out.push(code.and_then(char::from_u32).ok_or_else(|| format!("unknown entity &{ent};"))?);
            }
        }
        rest = &rest[end + 1..];
    }
    out.push_str(rest);
    Ok(out)
}

/// Escapes text for an XML element.
pub fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            c => out.push(c),
        }
    }
    out
}

/// Writes a value as a whole XML property list.
pub fn write(v: &Value) -> String {
    let mut out = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\">\n",
    );
    write_value(&mut out, v, 0);
    out.push_str("</plist>\n");
    out
}

fn write_value(out: &mut String, v: &Value, depth: usize) {
    let pad = "  ".repeat(depth);
    match v {
        Value::String(s) => {
            let _ = writeln!(out, "{pad}<string>{}</string>", escape(s));
        }
        Value::Bool(b) => {
            let _ = writeln!(out, "{pad}<{}/>", if *b { "true" } else { "false" });
        }
        Value::Integer(n) => {
            let _ = writeln!(out, "{pad}<integer>{n}</integer>");
        }
        Value::Real(n) => {
            let _ = writeln!(out, "{pad}<real>{n}</real>");
        }
        Value::Other(s) => {
            let _ = writeln!(out, "{pad}<string>{}</string>", escape(s));
        }
        Value::Array(a) => {
            let _ = writeln!(out, "{pad}<array>");
            for x in a {
                write_value(out, x, depth + 1);
            }
            let _ = writeln!(out, "{pad}</array>");
        }
        Value::Dict(kv) => {
            let _ = writeln!(out, "{pad}<dict>");
            for (k, x) in kv {
                let _ = writeln!(out, "{pad}  <key>{}</key>", escape(k));
                write_value(out, x, depth + 1);
            }
            let _ = writeln!(out, "{pad}</dict>");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What install.sh writes, byte for byte in shape (one line per element,
    /// no indentation inside the dict, a dict on one line).
    pub const INSTALL_SH_PLIST: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>Label</key><string>com.kunai.agent</string>
  <key>ProgramArguments</key><array>
    <string>/Users/me/.local/bin/kunai</string>
    <string>-addr</string>
    <string>100.64.0.9:8443</string>
  </array>
  <key>EnvironmentVariables</key><dict><key>PATH</key><string>/Users/me/.local/bin:/usr/bin</string></dict>
  <key>RunAtLoad</key><true/>
  <key>KeepAlive</key><true/>
</dict></plist>
"#;

    #[test]
    fn reads_what_install_sh_writes() {
        let v = parse(INSTALL_SH_PLIST).unwrap();
        assert_eq!(v.get("Label").and_then(Value::as_str), Some("com.kunai.agent"));
        let args: Vec<&str> = v.get("ProgramArguments").and_then(Value::as_array).unwrap().iter().filter_map(Value::as_str).collect();
        assert_eq!(args, ["/Users/me/.local/bin/kunai", "-addr", "100.64.0.9:8443"]);
        let env = v.get("EnvironmentVariables").unwrap();
        assert_eq!(env.get("PATH").and_then(Value::as_str), Some("/Users/me/.local/bin:/usr/bin"));
        assert_eq!(v.get("KeepAlive").and_then(Value::as_bool), Some(true));
    }

    #[test]
    fn reads_what_plutil_writes() {
        // plutil -convert xml1: tabs, sorted keys, empty forms, numbers.
        let xml = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\">\n<dict>\n\t<key>Empty</key>\n\t<string></string>\n\t<key>Also</key>\n\t<string/>\n\t<key>List</key>\n\t<array/>\n\t<key>N</key>\n\t<integer>10</integer>\n\t<key>Off</key>\n\t<false/>\n</dict>\n</plist>\n";
        let v = parse(xml).unwrap();
        assert_eq!(v.get("Empty"), Some(&Value::String(String::new())));
        assert_eq!(v.get("Also"), Some(&Value::String(String::new())));
        assert_eq!(v.get("List"), Some(&Value::Array(vec![])));
        assert_eq!(v.get("N"), Some(&Value::Integer(10)));
        assert_eq!(v.get("Off"), Some(&Value::Bool(false)));
    }

    #[test]
    fn decodes_entities_and_skips_comments() {
        let xml = "<plist><!-- a note --><dict><!-- and another --><key>A&amp;B</key><string>&lt;x&gt; &#65;&#x42; &quot;q&quot;</string></dict></plist>";
        let v = parse(xml).unwrap();
        assert_eq!(v.get("A&B").and_then(Value::as_str), Some("<x> AB \"q\""));
    }

    #[test]
    fn refuses_what_it_cannot_read() {
        assert!(parse("<html></html>").is_err());
        assert!(parse("<plist><dict><string>x</string></dict></plist>").is_err());
        assert!(parse("<plist><dict><key>k</key><string>x</dict></plist>").is_err());
        assert!(parse("<plist><string>&bogus;</string></plist>").is_err());
        assert!(parse("bplist00").is_err());
    }

    #[test]
    fn what_it_writes_reads_back() {
        let v = Value::Dict(vec![
            ("Label".into(), Value::String("dev.kunai.server".into())),
            ("ProgramArguments".into(), Value::Array(vec![Value::String("/A b/&<c>".into()), Value::String("-x".into())])),
            ("KeepAlive".into(), Value::Bool(true)),
            ("N".into(), Value::Integer(3)),
        ]);
        assert_eq!(parse(&write(&v)).unwrap(), v);
    }

    #[test]
    fn the_bundled_agent_definition_reads() {
        let v = parse(crate::local::BUNDLE_PLIST).unwrap();
        assert_eq!(v.get("Label").and_then(Value::as_str), Some(crate::local::LABEL));
        assert_eq!(v.get("KeepAlive").and_then(Value::as_bool), Some(true));
        assert_eq!(v.get("BundleProgram").and_then(Value::as_str), Some("Contents/MacOS/kunai-server"));
        let args: Vec<&str> = v.get("ProgramArguments").and_then(Value::as_array).unwrap().iter().filter_map(Value::as_str).collect();
        assert_eq!(args[1..], ["-options-file", crate::local::OPTIONS_ARG]);
        let assoc = v.get("AssociatedBundleIdentifiers").and_then(Value::as_array).unwrap();
        assert_eq!(assoc[0].as_str(), Some(crate::local::APP_BUNDLE_ID));
    }
}
