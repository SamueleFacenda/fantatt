//! The table grid behind an elimination bracket.
//!
//! The portal prints a bracket as one table whose first column holds the
//! entrants in seed order and whose later columns hold the winners, each cell
//! spanning twice the rows of the round before it. Reading the table as a
//! positioned grid — every cell placed at its column, its own rowspan
//! honored — turns that layout into one tie per wide cell: its two entrants
//! are the cells the two halves of its span point at, its winner is the name
//! it prints, and its sets are the points beside that name.

use scraper::ElementRef;
use scraper::{Html, Selector};

/// One placed cell of a table: where it sits, how far it reaches, and its
/// collapsed text.
#[derive(Debug, Clone)]
pub(crate) struct GridCell {
    pub(crate) row: usize,
    pub(crate) column: usize,
    pub(crate) row_span: usize,
    pub(crate) header: bool,
    pub(crate) text: String,
}

/// One row of a placed grid.
pub(crate) type GridRow = Vec<GridCell>;

/// One table of a page, with the label the page prints above it.
#[derive(Debug, Clone)]
pub(crate) struct Table {
    pub(crate) label: String,
    pub(crate) rows: Vec<GridRow>,
}

/// One block of data rows inside a table, and the label above it.
#[derive(Debug, Clone, Default)]
pub(crate) struct Block {
    pub(crate) label: String,
    pub(crate) rows: Vec<GridRow>,
}

/// One tie a block decides: where its cell sits, how many entrants its span
/// covers, and what the cell prints.
#[derive(Debug, Clone)]
pub(crate) struct WideCell {
    pub(crate) round: u32,
    pub(crate) first_row: usize,
    pub(crate) entrants: usize,
    pub(crate) column: usize,
    pub(crate) text: String,
}

impl Table {
    /// The data-row blocks of the table, split at header-only rows: a row of
    /// header cells with no text is a spacer, a row of header cells with text
    /// names the block that follows, and its label is the last header it
    /// prints — the placement window the block decides.
    pub(crate) fn blocks(&self) -> Vec<Block> {
        let mut builder = Blocks::new(&self.label);
        for row in &self.rows {
            builder.push(row);
        }
        builder.finish()
    }
}

/// The blocks of one table as they accumulate.
struct Blocks<'a> {
    blocks: Vec<Block>,
    current: Block,
    label: &'a str,
}

impl<'a> Blocks<'a> {
    fn new(label: &'a str) -> Self {
        Self {
            blocks: Vec::new(),
            current: Block::default(),
            label,
        }
    }

    /// One grid row folded into the block being built: a data row extends it,
    /// a header-only row closes it and names the next one.
    fn push(&mut self, row: &GridRow) {
        let data: GridRow = row.iter().filter(|cell| !cell.header).cloned().collect();
        if data.is_empty() {
            self.close();
            let named = header_label(row);
            if !named.is_empty() {
                self.current.label = named;
            }
            return;
        }
        if self.current.label.is_empty() {
            self.current.label = self.label.to_string();
        }
        self.current.rows.push(data);
    }

    fn finish(mut self) -> Vec<Block> {
        self.close();
        self.blocks
    }

    fn close(&mut self) {
        if !self.current.rows.is_empty() || !self.current.label.is_empty() {
            self.blocks.push(std::mem::take(&mut self.current));
        }
    }
}

/// The wide cells of one set of grid rows: one tie each, in row order.
pub(crate) fn matches(rows: &[GridRow]) -> Vec<WideCell> {
    rows.iter()
        .flat_map(|row| row.iter())
        .filter(|cell| cell.row_span > 1)
        .map(wide)
        .collect()
}

/// The cell of the given column covering the given row: an entrant for the
/// first column, the winner of an earlier round for the columns after it.
pub(crate) fn cell_at(rows: &[GridRow], column: usize, row: usize) -> Option<WideCell> {
    rows.iter()
        .flat_map(|cells| cells.iter())
        .find(|cell| cell.column == column && cell.row <= row && row < cell.row + cell.row_span)
        .map(wide)
}

/// The column a wide cell's entrants are decided in: the widest column
/// before its own.
pub(crate) fn previous_column(rows: &[GridRow], column: usize) -> Option<usize> {
    rows.iter()
        .flat_map(|cells| cells.iter())
        .map(|cell| cell.column)
        .filter(|existing| *existing < column)
        .max()
}

/// One grid row folded into the block being built.
fn wide(cell: &GridCell) -> WideCell {
    WideCell {
        round: cell.row_span.trailing_zeros(),
        first_row: cell.row,
        entrants: cell.row_span,
        column: cell.column,
        text: cell.text.clone(),
    }
}

/// The label a header-only row prints: its last header cell, the placement
/// window the block below it decides.
fn header_label(row: &[GridCell]) -> String {
    row.iter()
        .filter(|cell| cell.header)
        .map(|cell| cell.text.as_str())
        .rfind(|text| !text.is_empty())
        .unwrap_or_default()
        .to_string()
}

/// Every table of the page in document order, each with the italic label
/// printed above it.
pub(crate) fn tables(document: &Html) -> Vec<Table> {
    let selector = Selector::parse("i, table").expect("label or table selector");
    let mut label = String::new();
    let mut found = Vec::new();
    for element in document.select(&selector) {
        if element.value().name() == "i" {
            label = collapsed(&element.text().collect::<String>());
            continue;
        }
        found.push(Table {
            label: std::mem::take(&mut label),
            rows: grid_rows(element),
        });
    }
    found
}

/// The rows of one table as a positioned grid.
fn grid_rows(table: ElementRef<'_>) -> Vec<GridRow> {
    let row_selector = Selector::parse("tr").expect("row selector");
    let cell_selector = Selector::parse("th, td").expect("cell selector");
    let mut grid = Occupancy::default();
    table
        .select(&row_selector)
        .enumerate()
        .map(|(index, row)| {
            grid.place(
                RowPlacement {
                    index,
                    cells: &cell_selector,
                },
                row,
            )
        })
        .collect()
}

/// One table row as it is placed: its position and the cells it selects.
struct RowPlacement<'a> {
    index: usize,
    cells: &'a Selector,
}

/// Which grid positions earlier rows already reach into.
#[derive(Default)]
struct Occupancy(Vec<Vec<bool>>);

impl Occupancy {
    /// One row placed on the grid: each cell lands at the first free column
    /// its rowspan from earlier rows leaves it.
    fn place(&mut self, placement: RowPlacement<'_>, row: ElementRef<'_>) -> GridRow {
        let mut placed = Vec::new();
        let mut cursor = 0usize;
        for cell in row.select(placement.cells) {
            cursor = self.seat(
                Seat {
                    index: placement.index,
                    cursor,
                    cell,
                },
                &mut placed,
            );
        }
        placed
    }

    /// One cell seated at the first free column from the cursor, which it
    /// returns past the columns the cell reaches across.
    fn seat(&mut self, seat: Seat<'_>, placed: &mut GridRow) -> usize {
        let row_span = span(seat.cell.value().attr("rowspan"));
        let column_span = span(seat.cell.value().attr("colspan"));
        let cursor = self.free_column(seat.index, seat.cursor);
        self.mark(Extent {
            row: seat.index,
            column: cursor,
            rows: row_span,
            columns: column_span,
        });
        placed.push(seat.build(row_span, cursor));
        cursor + column_span
    }

    /// The first column of a row no earlier rowspan reaches into, from the
    /// cursor onward.
    fn free_column(&self, row: usize, from: usize) -> usize {
        let mut cursor = from;
        while self.is_occupied(row, cursor) {
            cursor += 1;
        }
        cursor
    }

    fn is_occupied(&self, row: usize, column: usize) -> bool {
        self.0
            .get(row)
            .and_then(|cells| cells.get(column))
            .copied()
            .unwrap_or(false)
    }

    fn mark(&mut self, extent: Extent) {
        for index in extent.row..extent.row + extent.rows {
            while self.0.len() <= index {
                self.0.push(Vec::new());
            }
            let target = &mut self.0[index];
            while target.len() < extent.column + extent.columns {
                target.push(false);
            }
            target[extent.column..extent.column + extent.columns].fill(true);
        }
    }
}

/// The rectangle one placed cell reaches into.
struct Extent {
    row: usize,
    column: usize,
    rows: usize,
    columns: usize,
}

/// One cell waiting for its column: its row, where the cursor stands, and
/// the element itself.
struct Seat<'a> {
    index: usize,
    cursor: usize,
    cell: ElementRef<'a>,
}

impl Seat<'_> {
    /// The placed cell, at the column it was seated in.
    fn build(&self, row_span: usize, column: usize) -> GridCell {
        GridCell {
            row: self.index,
            column,
            row_span,
            header: self.cell.value().name() == "th",
            text: collapsed(&self.cell.text().collect::<String>()),
        }
    }
}

fn span(attribute: Option<&str>) -> usize {
    attribute
        .and_then(|value| value.trim().parse::<usize>().ok())
        .filter(|value| *value > 0)
        .unwrap_or(1)
}

fn collapsed(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::html::parse_page;

    /// The entrants of one block: the single-row cells of its first column,
    /// in row order.
    fn entrants(block: &Block) -> Vec<String> {
        let Some(first_column) = block
            .rows
            .iter()
            .flat_map(|row| row.iter().map(|cell| cell.column))
            .min()
        else {
            return Vec::new();
        };
        block
            .rows
            .iter()
            .flat_map(|row| row.iter())
            .filter(|cell| cell.column == first_column && cell.row_span == 1)
            .map(|cell| cell.text.clone())
            .collect()
    }

    #[test]
    fn a_bracket_table_reads_one_tie_per_wide_cell() {
        let page = br#"<html><body><table>
        <tr><td>A</td><td rowspan="2">A<br>11,9</td><td rowspan="4">A<br>11,7,5</td></tr>
        <tr><td>B</td></tr>
        <tr><td>C</td><td rowspan="2">C<br>11,8</td></tr>
        <tr><td>D</td></tr>
        </table></body></html>"#;
        let table = &tables(&parse_page(page))[0];
        let block = &table.blocks()[0];
        assert_eq!(entrants(block), ["A", "B", "C", "D"]);
        let matches = matches(&table.rows);
        assert_eq!(matches.len(), 3);
        assert_eq!(matches[1].round, 2);
        assert_eq!(matches[1].entrants, 4);
        // why: the page runs the winner and the set points together with no
        // separator, so a cell carries both
        let semi = cell_at(&table.rows, 1, 0).expect("the first semi-final");
        assert_eq!(semi.text, "A11,9");
        let other = cell_at(&table.rows, 1, 2).expect("the second semi-final");
        assert_eq!(other.text, "C11,8");
    }

    #[test]
    fn a_labeled_table_carries_the_label_printed_above_it() {
        let page = br#"<html><body>
        <i>Tabellone principale</i><br><table><tr><td>A</td></tr></table>
        <i>Tabellone di consolazione</i><br><table><tr><td>Z</td></tr></table>
        </body></html>"#;
        let labels: Vec<String> = tables(&parse_page(page))
            .into_iter()
            .map(|table| table.label)
            .collect();
        assert_eq!(
            labels,
            ["Tabellone principale", "Tabellone di consolazione"]
        );
    }

    #[test]
    fn a_placement_branch_splits_at_its_header_rows() {
        let page = br#"<html><body><table>
        <tr><th colspan='2'>&nbsp;</th></tr>
        <tr><th>Pos 3-4</th><th>Pos 3</th></tr>
        <tr><th colspan='1'>&nbsp;</th><td>P1</td><td rowspan='2'>P1<br>11,9</td></tr>
        <tr><th colspan='1'>&nbsp;</th><td>P2</td></tr>
        </table></body></html>"#;
        let table = &tables(&parse_page(page))[0];
        let block = &table.blocks()[0];
        assert_eq!(block.label, "Pos 3");
        assert_eq!(entrants(block), ["P1", "P2"]);
        assert_eq!(matches(&table.rows).len(), 1);
        assert_eq!(matches(&table.rows)[0].text, "P111,9");
    }

    #[test]
    fn a_colspan_header_shifts_the_data_columns_with_it() {
        let page = br#"<html><body><table>
        <tr><th colspan='4'>&nbsp;</th></tr>
        <tr><th colspan='3'>&nbsp;</th><td>P1</td><td rowspan='2'>P1<br>11,9</td></tr>
        <tr><th colspan='3'>&nbsp;</th><td>P2</td></tr>
        </table></body></html>"#;
        let table = &tables(&parse_page(page))[0];
        assert_eq!(entrants(&table.blocks()[0]), ["P1", "P2"]);
        assert_eq!(matches(&table.rows).len(), 1);
    }
}
