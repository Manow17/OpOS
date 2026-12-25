//! Prints the tables' text, for `cargo xtask d3d-check`.

fn main() {
    print!("{}", opos_d3d_abi::table::text());
}
