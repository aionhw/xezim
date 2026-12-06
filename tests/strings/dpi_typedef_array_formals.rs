use super::assert_dpi_pass;

/// IEEE 1800-2023 §6.18, §7.4 and §35.5.6: a typedef contributes its
/// unpacked dimensions to the DPI formal (§26.3, H.7.6, H.7.8).
#[test]
fn dpi_typedef_array_formals_test() {
    assert_dpi_pass(
        "tests/dpi/dpi_typedef_array_formals_test.c",
        "dpi_typedef_array_formals",
        "tests/dpi/dpi_typedef_array_formals_test.sv",
    );
}

/// IEEE 1800-2023 §3.12.1, §6.20.2, §13.4.2, §35.5.4: lone-top shadowed $unit
/// exports isolate recursive/cross-export dispatch, 2D/3D/ranged unit params,
/// and static output formals from top-level shadowing subroutines.
#[test]
fn dpi_unit_export_shadow_isolation_test() {
    assert_dpi_pass(
        "tests/dpi/dpi_unit_export_shadow_isolation_test.c",
        "dpi_unit_export_shadow_isolation",
        "tests/dpi/dpi_unit_export_shadow_isolation_test.sv",
    );
}
