//! HTML table `rowspan`/`colspan` normalization prior to Markdown conversion.

use scraper::{ElementRef, Selector};
use url::Url;

use super::pruning::{CitationMap, escape_html, is_noise_node, render_inline_clean};

/// Expand `rowspan`/`colspan` cells into a clean rectangular HTML table.
pub(crate) fn normalize_table(
    table: ElementRef<'_>,
    base: Option<&Url>,
    cites: &mut CitationMap,
) -> String {
    let Ok(tr_sel) = Selector::parse("tr") else {
        return String::new();
    };
    let Ok(cell_sel) = Selector::parse("th, td") else {
        return String::new();
    };

    let mut grid: Vec<Vec<(String, bool)>> = Vec::new();
    let mut occupied: Vec<Vec<bool>> = Vec::new();

    for (r_idx, tr) in table.select(&tr_sel).enumerate() {
        while grid.len() <= r_idx {
            grid.push(Vec::new());
            occupied.push(Vec::new());
        }
        let mut col = 0usize;
        for cell in tr.select(&cell_sel) {
            if is_noise_node(cell) {
                continue;
            }
            while occupied[r_idx].get(col).copied().unwrap_or(false) {
                col += 1;
            }
            let rowspan = cell
                .value()
                .attr("rowspan")
                .and_then(|s| s.trim().parse::<usize>().ok())
                .unwrap_or(1)
                .clamp(1, 20);
            let colspan = cell
                .value()
                .attr("colspan")
                .and_then(|s| s.trim().parse::<usize>().ok())
                .unwrap_or(1)
                .clamp(1, 20);
            let is_header = cell.value().name() == "th";
            let text = render_inline_clean(cell, base, cites)
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ");

            for dr in 0..rowspan {
                let rr = r_idx + dr;
                while grid.len() <= rr {
                    grid.push(Vec::new());
                    occupied.push(Vec::new());
                }
                for dc in 0..colspan {
                    let cc = col + dc;
                    while grid[rr].len() <= cc {
                        grid[rr].push((String::new(), false));
                        occupied[rr].push(false);
                    }
                    grid[rr][cc] = (text.clone(), is_header);
                    occupied[rr][cc] = true;
                }
            }
            col += colspan;
        }
    }

    let max_cols = grid.iter().map(Vec::len).max().unwrap_or(0);
    if max_cols == 0 || grid.is_empty() {
        return String::new();
    }

    let mut out = String::from("<table><thead><tr>");
    for c in 0..max_cols {
        let cell_text = grid[0].get(c).map(|(t, _)| t.as_str()).unwrap_or("");
        out.push_str("<th>");
        out.push_str(&escape_html(cell_text));
        out.push_str("</th>");
    }
    out.push_str("</tr></thead><tbody>");
    for row in grid.iter().skip(1) {
        out.push_str("<tr>");
        for c in 0..max_cols {
            let cell_text = row.get(c).map(|(t, _)| t.as_str()).unwrap_or("");
            out.push_str("<td>");
            out.push_str(&escape_html(cell_text));
            out.push_str("</td>");
        }
        out.push_str("</tr>");
    }
    out.push_str("</tbody></table>");
    out
}
