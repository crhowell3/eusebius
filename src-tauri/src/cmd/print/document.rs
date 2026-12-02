//! A report as plain data (title, sections, rows) and the HTML page it
//! prints as. Every report uses this one layout, so they all look alike.

use std::fmt::Write;

/// A table column. `width` is any CSS width, e.g. `"70px"` or `"30%"`.
pub struct Column {
    pub label: &'static str,
    pub width: Option<&'static str>,
}

/// A column that takes the remaining width.
pub const fn col(label: &'static str) -> Column {
    Column { label, width: None }
}

/// A column with a fixed width.
pub const fn col_w(label: &'static str, width: &'static str) -> Column {
    Column {
        label,
        width: Some(width),
    }
}

/// One titled table in a report.
pub struct Section {
    pub heading: Option<String>,
    /// Small text shown beside the heading (e.g. a category name).
    pub note: Option<String>,
    pub columns: Vec<Column>,
    /// Cell text. A `\n` inside a cell becomes a line break.
    pub rows: Vec<Vec<String>>,
    /// Empty rows appended after the data, for people to write in.
    pub blank_rows: u32,
    /// Shown when there are no rows and no blank rows.
    pub empty_text: &'static str,
}

impl Section {
    pub const fn new(columns: Vec<Column>, rows: Vec<Vec<String>>) -> Self {
        Self {
            heading: None,
            note: None,
            columns,
            rows,
            blank_rows: 0,
            empty_text: "No records.",
        }
    }

    #[must_use]
    pub fn heading(mut self, heading: impl Into<String>) -> Self {
        self.heading = Some(heading.into());
        self
    }
}

pub struct Report {
    pub title: String,
    /// Describes the options used, e.g. "Active members · Including children".
    pub subtitle: String,
    pub sections: Vec<Section>,
}

impl Report {
    pub fn row_count(&self) -> usize {
        self.sections.iter().map(|s| s.rows.len()).sum()
    }
}

/// Escapes text for HTML element content and attribute values.
pub fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(c),
        }
    }
    out
}

fn cell_html(text: &str) -> String {
    if text.trim().is_empty() {
        return "&nbsp;".to_string();
    }
    escape(text).replace('\n', "<br>")
}

fn render_section(out: &mut String, section: &Section) {
    out.push_str("<section class=\"section\">");

    if let Some(heading) = &section.heading {
        let _ = write!(out, "<h2 class=\"section-heading\">{}", escape(heading));
        if let Some(note) = &section.note {
            let _ = write!(out, " <span class=\"section-note\">{}</span>", escape(note));
        }
        out.push_str("</h2>");
    }

    out.push_str("<table><colgroup>");
    for column in &section.columns {
        match column.width {
            Some(width) => {
                let _ = write!(out, "<col style=\"width: {}\">", escape(width));
            }
            None => out.push_str("<col>"),
        }
    }
    out.push_str("</colgroup><thead><tr>");
    for column in &section.columns {
        let _ = write!(out, "<th>{}</th>", escape(column.label));
    }
    out.push_str("</tr></thead><tbody>");

    for row in &section.rows {
        out.push_str("<tr>");
        for cell in row {
            let _ = write!(out, "<td>{}</td>", cell_html(cell));
        }
        out.push_str("</tr>");
    }

    for _ in 0..section.blank_rows {
        out.push_str("<tr class=\"blank\">");
        for _ in &section.columns {
            out.push_str("<td>&nbsp;</td>");
        }
        out.push_str("</tr>");
    }

    if section.rows.is_empty() && section.blank_rows == 0 {
        let _ = write!(
            out,
            "<tr><td class=\"empty\" colspan=\"{}\">{}</td></tr>",
            section.columns.len(),
            escape(section.empty_text)
        );
    }

    out.push_str("</tbody></table></section>");
}

/// The full printable page. `printed_on` is shown in the header.
pub fn render(report: &Report, printed_on: &str) -> String {
    let mut body = String::new();
    for section in &report.sections {
        render_section(&mut body, section);
    }

    format!(
        r#"<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="utf-8">
<title>{title}</title>
<style>{STYLES}</style>
</head>
<body>
<div class="toolbar">
  <button type="button" class="btn-print" onclick="window.print()">Print / Save as PDF</button>
  <span class="toolbar-info">To save a PDF, choose “Save as PDF” as the printer.</span>
</div>
<main class="page">
  <header class="report-header">
    <div>
      <h1 class="report-title">{title}</h1>
      <p class="report-subtitle">{subtitle}</p>
    </div>
    <p class="report-meta">Printed {printed_on}</p>
  </header>
  {body}
</main>
</body>
</html>"#,
        title = escape(&report.title),
        subtitle = escape(&report.subtitle),
        printed_on = escape(printed_on),
    )
}

const STYLES: &str = r"
* { box-sizing: border-box; margin: 0; padding: 0; }
@page { margin: 0.6in; }
body {
    font-family: 'Helvetica Neue', Arial, sans-serif;
    font-size: 11pt;
    line-height: 1.35;
    color: #111;
    background: #fff;
}
.toolbar {
    position: sticky;
    top: 0;
    display: flex;
    align-items: center;
    gap: 12px;
    padding: 10px 24px;
    background: #f9f9f8;
    border-bottom: 1px solid #e5e5e2;
}
.btn-print {
    height: 36px;
    padding: 0 16px;
    font: inherit;
    font-size: 13px;
    font-weight: 500;
    color: #fff;
    background: #4a5fad;
    border: 0;
    cursor: pointer;
}
.btn-print:hover { background: #3a4e96; }
.btn-print:focus-visible { outline: 3px solid rgba(74, 95, 173, 0.35); outline-offset: 2px; }
.toolbar-info { font-size: 12px; color: #5c5c58; }
.page { max-width: 8in; margin: 0 auto; padding: 32px 24px; }
.report-header {
    display: flex;
    justify-content: space-between;
    align-items: flex-end;
    gap: 16px;
    padding-bottom: 10px;
    margin-bottom: 18px;
    border-bottom: 2px solid #111;
}
.report-title { font-size: 18pt; font-weight: 700; line-height: 1.2; }
.report-subtitle { margin-top: 2px; font-size: 10pt; color: #444; }
.report-meta { font-size: 9pt; color: #444; white-space: nowrap; }
.section { margin-bottom: 20px; }
.section-heading {
    font-size: 12pt;
    font-weight: 700;
    padding: 4px 0;
    margin-bottom: 4px;
    border-bottom: 1px solid #999;
    break-after: avoid;
}
.section-note { font-size: 9pt; font-weight: 400; color: #444; margin-left: 6px; }
table { width: 100%; border-collapse: collapse; table-layout: fixed; }
th {
    text-align: left;
    font-size: 8.5pt;
    font-weight: 700;
    text-transform: uppercase;
    letter-spacing: 0.05em;
    color: #444;
    padding: 4px 6px;
    border-bottom: 1px solid #999;
}
td {
    padding: 5px 6px;
    vertical-align: top;
    border-bottom: 1px solid #ddd;
    overflow-wrap: break-word;
}
tr { break-inside: avoid; }
tr.blank td { height: 26px; border-bottom-color: #999; }
td.empty { color: #666; font-style: italic; }
@media print {
    .toolbar { display: none; }
    .page { max-width: none; padding: 0; }
}
";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escapes_markup_in_names() {
        assert_eq!(
            escape("Tom & Jerry <script>\"'"),
            "Tom &amp; Jerry &lt;script&gt;&quot;&#39;"
        );
    }

    #[test]
    fn renders_rows_blank_lines_and_empty_text() {
        let mut with_blanks = Section::new(vec![col("Name"), col_w("Phone", "120px")], vec![]);
        with_blanks.blank_rows = 2;
        let report = Report {
            title: "Test & Title".to_string(),
            subtitle: "Everyone".to_string(),
            sections: vec![
                Section::new(
                    vec![col("Name"), col("Phone")],
                    vec![vec!["Ann <A>".to_string(), "Line 1\nLine 2".to_string()]],
                )
                .heading("Choir"),
                with_blanks,
                Section::new(vec![col("Name")], vec![]),
            ],
        };
        let html = render(&report, "March 1, 2026");

        assert!(html.contains("<title>Test &amp; Title</title>"));
        assert!(html.contains("<td>Ann &lt;A&gt;</td>"));
        assert!(html.contains("Line 1<br>Line 2"));
        assert_eq!(html.matches("<tr class=\"blank\">").count(), 2);
        assert!(html.contains("colspan=\"1\">No records.</td>"));
        assert!(html.contains("<col style=\"width: 120px\">"));
        assert_eq!(report.row_count(), 1);
    }
}
