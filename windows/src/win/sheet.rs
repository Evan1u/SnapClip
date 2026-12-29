//! The table found in the picture, shown below the toolbar before it is copied.

use super::gfx::*;
use crate::core::geom::*;
use crate::core::lang::tr;
use crate::core::table::Table;
use crate::core::table_export as export;
use crate::trf;

const ROW: f32 = 24.0;
const TITLE: f32 = 26.0;
/// More rows are reached with the mouse wheel.
const SHOWN: usize = 6;
const MIN_W: f32 = 420.0;
const MAX_W: f32 = 720.0;
const DOUBT: u32 = 0xE08A00;

pub struct Sheet {
    pub table: Table,
    doubtful: Vec<Vec<bool>>,
    doubts: usize,
    widths: Vec<f32>,
    top: usize,
    /// The part of the panel that scrolls, from the last paint.
    area: R,
}

impl Sheet {
    pub fn new(gfx: &Gfx, table: Table) -> Sheet {
        let doubtful = export::doubtful(&table.rows);
        let doubts = doubtful.iter().flatten().filter(|d| **d).count();
        let columns = table.rows[0].len();
        // The first rows tell enough about the widths of a long table.
        let wide = |c: usize| {
            let text = table.rows.iter().take(60).map(|r| gfx.text_width(&r[c], ty(12.0)));
            text.fold(16.0, f32::max) + 17.0
        };
        let mut widths: Vec<f32> = (0..columns).map(wide).collect();
        // Shorten the widest columns until everything fits.
        let mut limit: f32 = 260.0;
        loop {
            widths.iter_mut().for_each(|w| *w = w.min(limit));
            if widths.iter().sum::<f32>() <= MAX_W || limit < 24.0 {
                break;
            }
            limit *= 0.9;
        }
        Sheet { table, doubtful, doubts, widths, top: 0, area: R::default() }
    }

    pub fn size(&self) -> (f32, f32) {
        let w = self.widths.iter().sum::<f32>().clamp(MIN_W, MAX_W);
        (w, TITLE + self.table.rows.len().min(SHOWN) as f32 * ROW)
    }

    /// Returns whether the wheel belongs to the table.
    pub fn scroll(&mut self, mouse: P, notches: f32) -> bool {
        if !self.area.contains(mouse) {
            return false;
        }
        let last = self.table.rows.len().saturating_sub(SHOWN);
        self.top = (self.top as f32 - notches).round().clamp(0.0, last as f32) as usize;
        true
    }

    /// `k` turns the units of the panel into those of the mouse.
    pub fn paint(&mut self, d: &Painter, b: R, fg: u32, k: f32) {
        let rows = &self.table.rows;
        let size = trf!("表格：{} 行 × {} 列", "Table: {} rows × {} columns", rows.len(), self.widths.len());
        d.text(&size, r(b.x, b.y, b.w, TITLE - 6.0), ty(12.0).bold(), fg, 0.9);
        let hint = if self.table.uncertain {
            tr("请检查列位置", "Check the columns").to_string()
        } else if self.doubts > 0 {
            trf!("标出的 {} 格请核对", "Check the marked cells: {}", self.doubts)
        } else {
            tr("复制前请核对数字", "Check the numbers before you copy").to_string()
        };
        let ink = if self.table.uncertain || self.doubts > 0 { DOUBT } else { fg };
        d.text(&hint, r(b.x, b.y, b.w, TITLE - 6.0), ty(12.0).right(), ink, if ink == fg { 0.6 } else { 1.0 });

        let shown = rows.len().min(SHOWN);
        let grid = r(b.x, b.y + TITLE, b.w, shown as f32 * ROW);
        self.area = r(grid.x * k, grid.y * k, grid.w * k, grid.h * k);
        let total = self.widths.iter().sum::<f32>().min(b.w);
        d.clip(grid, || {
            for i in 0..shown {
                let (n, y) = (self.top + i, grid.y + i as f32 * ROW);
                let mut x = grid.x;
                for (c, w) in self.widths.iter().enumerate() {
                    let cell = r(x, y, *w, ROW);
                    if self.doubtful[n][c] {
                        d.rect(cell, DOUBT, 0.2);
                    }
                    let inner = r(x + 8.0, y, w - 9.0, ROW);
                    let t = if n == 0 { ty(12.0).bold() } else { ty(12.0) };
                    d.clip(inner, || d.text(&rows[n][c], inner, t, fg, 0.9));
                    d.rect(r(x, y, 1.0, ROW), fg, 0.12);
                    x += w;
                }
                d.rect(r(grid.x, y, total, 1.0), fg, 0.12);
            }
            d.rect(r(grid.x + total - 1.0, grid.y, 1.0, grid.h), fg, 0.12);
            d.rect(r(grid.x, grid.bottom() - 1.0, total, 1.0), fg, 0.12);
        });
        if rows.len() > shown {
            let bar = grid.h * shown as f32 / rows.len() as f32;
            let y = grid.y + (grid.h - bar) * self.top as f32 / (rows.len() - shown) as f32;
            d.round(r(b.right() - 4.0, y, 3.0, bar), 1.5, fg, 0.35);
        }
    }

    /// What to say after copying.
    pub fn copied(&self) -> String {
        let done = tr("已复制表格，可以粘贴到 Excel", "Table copied. Paste it into Excel.").to_string();
        match self.table.rows.iter().flatten().filter(|s| export::formula(s)).count() {
            0 => done,
            n => done + &trf!("；{n} 格像公式，前面加了空格", " Cells that look like formulas got a space in front: {n}"),
        }
    }
}
