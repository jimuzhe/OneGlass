#!/usr/bin/env python3
import json
import os
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
LOCALES_PATH = os.path.join(ROOT, "protocol", "locales.json")

with open(LOCALES_PATH, "r", encoding="utf-8") as f:
    data = json.load(f)

app_links = data["appLinks"]
locales = data["locales"]
supported = ["zh-Hans", "zh-Hant", "en", "ja"]
base_keys = sorted(locales["zh-Hans"].keys())

for loc in supported:
    if loc not in locales:
        print(f"[FAIL] Missing locale {loc}", file=sys.stderr)
        sys.exit(1)
    for k in base_keys:
        if k not in locales[loc] or not str(locales[loc][k]).strip():
            print(f"[FAIL] Missing key {k} in {loc}", file=sys.stderr)
            sys.exit(1)


def esc(s: str) -> str:
    return (
        s.replace("\\", "\\\\")
        .replace('"', '\\"')
        .replace("\n", "\\n")
        .replace("\r", "")
    )


# 1. Generate Swift i18n file
swift_lines = [
    "// AUTO-GENERATED FROM protocol/locales.json — DO NOT EDIT MANUALLY",
    "import Foundation",
    "",
    "enum AppLinks {",
]
for k, v in app_links.items():
    swift_lines.append(f'    static let {k} = "{esc(v)}"')
swift_lines += [
    "}",
    "",
    "enum I18nCatalog {",
    '    static let supportedLocales = ["zh-Hans", "zh-Hant", "en", "ja"]',
    "    static let table: [String: [String: String]] = [",
]
for loc in supported:
    swift_lines.append(f'        "{loc}": [')
    for k in base_keys:
        swift_lines.append(f'            "{esc(k)}": "{esc(locales[loc][k])}",')
    swift_lines.append("        ],")
swift_lines += [
    "    ]",
    "",
    "    static func resolveLocale(_ pref: String) -> String {",
    '        if pref != "system", table[pref] != nil { return pref }',
    "        let sys = (Locale.preferredLanguages.first ?? \"en\").lowercased()",
    '        if sys.hasPrefix("zh") {',
    '            if sys.contains("hant") || sys.contains("tw") || sys.contains("hk") || sys.contains("mo") {',
    '                return "zh-Hant"',
    "            }",
    '            return "zh-Hans"',
    "        }",
    '        if sys.hasPrefix("ja") { return "ja" }',
    '        return "en"',
    "    }",
    "",
    "    static func tr(_ locale: String, _ key: String, _ vars: [String: String] = [:]) -> String {",
    '        let lang = table[locale] != nil ? locale : "en"',
    '        var out = table[lang]?[key] ?? table["en"]?[key] ?? key',
    "        for (vk, vv) in vars {",
    '            out = out.replacingOccurrences(of: "{\\(vk)}", with: vv)',
    "        }",
    "        return out",
    "    }",
    "}",
    "",
]

os.makedirs(os.path.join(ROOT, "macos", "Sources"), exist_ok=True)
with open(os.path.join(ROOT, "macos", "Sources", "GeneratedI18n.swift"), "w", encoding="utf-8") as f:
    f.write("\n".join(swift_lines))

# 2. Generate Rust i18n file
rust_lines = [
    "// AUTO-GENERATED FROM protocol/locales.json — DO NOT EDIT MANUALLY",
    "#![allow(dead_code)]",
    "",
]
for k, v in app_links.items():
    const_name = "LINK_" + "".join(["_" + c if c.isupper() else c.upper() for c in k])
    rust_lines.append(f'pub const {const_name}: &str = "{esc(v)}";')

rust_lines += [
    "",
    "pub fn lookup(locale: &str, key: &str) -> &'static str {",
    "    match locale {",
]
for loc in supported:
    rust_lines.append(f'        "{loc}" => match key {{')
    for k in base_keys:
        rust_lines.append(f'            "{esc(k)}" => "{esc(locales[loc][k])}",')
    rust_lines.append('            _ => "",')
    rust_lines.append("        },")
rust_lines += [
    '        _ => lookup("en", key),',
    "    }",
    "}",
    "",
    "pub fn tr(locale: &str, key: &str, vars: &[(&str, &str)]) -> String {",
    "    let base = lookup(locale, key);",
    '    let tpl = if base.is_empty() { lookup("en", key) } else { base };',
    "    let mut out = if tpl.is_empty() { key.to_string() } else { tpl.to_string() };",
    "    for (k, v) in vars {",
    '        out = out.replace(&format!("{{{}}}", k), v);',
    "    }",
    "    out",
    "}",
    "",
]

os.makedirs(os.path.join(ROOT, "windows", "src"), exist_ok=True)
with open(os.path.join(ROOT, "windows", "src", "generated_i18n.rs"), "w", encoding="utf-8") as f:
    f.write("\n".join(rust_lines))

print(f"[gen_i18n] Generated Swift & Rust 4-locale catalogs ({len(base_keys)} keys x 4 locales).")
