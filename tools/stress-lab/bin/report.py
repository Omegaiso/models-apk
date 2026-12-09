#!/usr/bin/env python3
"""Genera un index.html sencillo a partir del summary.json de k6."""
from __future__ import annotations

import html
import json
import sys
from datetime import datetime
from pathlib import Path


def walk_checks(group: dict, out: list[tuple[str, int, int]]) -> None:
    checks = group.get("checks") or {}
    if isinstance(checks, dict):
        items = checks.items()
    elif isinstance(checks, list):
        items = ((c.get("name", ""), c) for c in checks if isinstance(c, dict))
    else:
        items = ()

    for name, check in items:
        if not isinstance(check, dict):
            continue
        out.append(
            (
                str(name or check.get("name", "")),
                int(check.get("passes", 0)),
                int(check.get("fails", 0)),
            )
        )

    groups = group.get("groups") or {}
    if isinstance(groups, dict):
        children = groups.values()
    elif isinstance(groups, list):
        children = groups
    else:
        children = ()
    for child in children:
        if isinstance(child, dict):
            walk_checks(child, out)


def main() -> int:
    if len(sys.argv) < 4:
        print("uso: report.py DIR ESCENARIO BASE_URL", file=sys.stderr)
        return 2

    out = Path(sys.argv[1])
    scenario = sys.argv[2]
    base = sys.argv[3]
    summary_path = out / "summary.json"
    if not summary_path.is_file():
        print(f"no existe {summary_path}", file=sys.stderr)
        return 1

    data = json.loads(summary_path.read_text(encoding="utf-8"))
    metrics = data.get("metrics", {}) or {}
    checks: list[tuple[str, int, int]] = []
    walk_checks(data.get("root_group", {}) or {}, checks)

    rows = []
    for name in sorted(metrics):
        values = metrics[name].get("values", {}) or {}
        shown = ", ".join(
            f"{k}={v}" for k, v in values.items() if k in {"count", "rate", "avg", "min", "max", "p(90)", "p(95)"}
        )
        rows.append(
            "<tr><td><code>{}</code></td><td>{}</td></tr>".format(
                html.escape(name), html.escape(shown)
            )
        )

    check_rows = []
    for name, passes, fails in checks:
        ok = fails == 0
        check_rows.append(
            "<tr><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>".format(
                html.escape(name), passes, fails, "OK" if ok else "FALLO"
            )
        )

    screenshots = sorted(p.name for p in out.glob("*.png"))
    images = "\n".join(
        '<figure><img src="{}" alt="{}"><figcaption>{}</figcaption></figure>'.format(
            html.escape(name), html.escape(name), html.escape(name)
        )
        for name in screenshots
    )
    if not images:
        images = "<p>Sin capturas en este escenario.</p>"

    now = datetime.now().strftime("%Y-%m-%d %H:%M:%S")
    html_doc = f"""<!doctype html>
<html lang="es">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>k6 · {html.escape(scenario)} · {html.escape(base)}</title>
<style>
  :root {{ color-scheme: dark; }}
  body {{ margin: 0; padding: 24px; font-family: ui-sans-serif, system-ui, -apple-system, Segoe UI, sans-serif;
         background: #11151a; color: #e6edf3; }}
  h1 {{ margin: 0 0 4px; font-size: 24px; }}
  h2 {{ margin-top: 28px; font-size: 18px; }}
  .meta {{ color: #8b949e; margin-bottom: 20px; }}
  a {{ color: #58a6ff; }}
  table {{ border-collapse: collapse; width: 100%; margin: 8px 0 16px; }}
  th, td {{ text-align: left; padding: 8px 10px; border-bottom: 1px solid #30363d; vertical-align: top; }}
  th {{ color: #8b949e; font-weight: 600; }}
  code {{ color: #79c0ff; }}
  .ok {{ color: #3fb950; }} .bad {{ color: #f85149; }}
  figure {{ margin: 0 0 20px; }}
  img {{ max-width: 100%; border: 1px solid #30363d; border-radius: 10px; background: #fff; }}
  figcaption {{ color: #8b949e; font-size: 12px; margin-top: 4px; }}
  .links a {{ margin-right: 16px; }}
</style>
</head>
<body>
<h1>k6 · {html.escape(scenario)}</h1>
<div class="meta">{html.escape(base)} · {now} · <a href="k6.log">log</a> · <a href="summary.json">summary.json</a> · <a href="http://127.0.0.1:3000/d/k6-load">Grafana</a> · <a href="http://127.0.0.1:8765/">diseño (mac-probar)</a></div>

<h2>Métricas</h2>
<table><thead><tr><th>Métrica</th><th>Valores</th></tr></thead><tbody>
{''.join(rows) or '<tr><td colspan="2">Sin métricas</td></tr>'}
</tbody></table>

<h2>Checks</h2>
<table><thead><tr><th>Check</th><th>OK</th><th>Fallos</th><th>Estado</th></tr></thead><tbody>
{''.join(check_rows) or '<tr><td colspan="4">Sin checks</td></tr>'}
</tbody></table>

<h2>Capturas</h2>
{images}
</body>
</html>
"""
    (out / "index.html").write_text(html_doc, encoding="utf-8")
    print(f"Informe escrito en {out / 'index.html'}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
