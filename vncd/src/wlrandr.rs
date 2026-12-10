//! Live screen resize of the labwc flavor with the `wlr-randr` command.
//!
//! labwc runs one output on the wlroots headless backend. A custom mode of
//! any size can be set on it, and wayvnc tells VNC clients the new size.

use crate::config::Resolution;

/// The output `wlr-randr --json` reports first, and its current mode.
#[derive(Debug, PartialEq, Eq)]
pub struct Output {
    pub name: String,
    pub current: Option<Resolution>,
}

pub fn parse(json: &str) -> Option<Output> {
    let outputs: serde_json::Value = serde_json::from_str(json).ok()?;
    let first = outputs.as_array()?.first()?;
    let name = first.get("name")?.as_str()?.to_string();
    let current = first
        .get("modes")
        .and_then(|m| m.as_array())
        .and_then(|modes| {
            modes
                .iter()
                .find(|m| m.get("current").and_then(|c| c.as_bool()) == Some(true))
        })
        .and_then(|m| {
            Some(Resolution {
                width: m.get("width")?.as_u64()?.try_into().ok()?,
                height: m.get("height")?.as_u64()?.try_into().ok()?,
            })
        });
    Some(Output { name, current })
}

/// `wlr-randr` arguments that set `output` to `res`.
pub fn plan(output: &Output, res: Resolution) -> Vec<String> {
    vec![
        "--output".into(),
        output.name.clone(),
        "--custom-mode".into(),
        res.to_string(),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEADLESS: &str = r#"[
  {
    "name": "HEADLESS-1",
    "description": "Headless output 1",
    "make": null,
    "enabled": true,
    "modes": [
      { "width": 1920, "height": 1080, "refresh": 0.0, "preferred": false, "current": false },
      { "width": 1280, "height": 720, "refresh": 0.000000, "preferred": false, "current": true }
    ],
    "position": { "x": 0, "y": 0 },
    "scale": 1.000000
  }
]"#;

    fn r(width: u32, height: u32) -> Resolution {
        Resolution { width, height }
    }

    #[test]
    fn parses_current_mode() {
        let o = parse(HEADLESS).unwrap();
        assert_eq!(o.name, "HEADLESS-1");
        assert_eq!(o.current, Some(r(1280, 720)));
    }

    #[test]
    fn output_without_current_mode() {
        let o = parse(r#"[{"name":"HEADLESS-2","modes":[]}]"#).unwrap();
        assert_eq!(o.name, "HEADLESS-2");
        assert_eq!(o.current, None);
    }

    #[test]
    fn nothing_to_parse() {
        assert_eq!(parse("[]"), None);
        assert_eq!(parse("not json"), None);
        assert_eq!(parse(r#"[{"modes":[]}]"#), None);
    }

    #[test]
    fn custom_mode() {
        let o = parse(HEADLESS).unwrap();
        assert_eq!(
            plan(&o, r(1600, 900)),
            ["--output", "HEADLESS-1", "--custom-mode", "1600x900"]
        );
    }
}
