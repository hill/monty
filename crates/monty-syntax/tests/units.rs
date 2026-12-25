use monty_syntax::format::format_source;
use monty_syntax::parse;

#[test]
fn units_keep_their_spelling() {
    for unit in ["m", "m/s", "m/s^2", "1/s", "kg*m^2/s^2", "deg/rad"] {
        let src = format!("let x: num[{unit}] = 1\n");
        assert_eq!(format_source(&src).unwrap(), src);
    }
}

#[test]
fn a_list_of_numbers_is_still_a_list() {
    let src = "let x: num[] = [1]\nlet y: num[m][] = [1]\n";
    assert_eq!(format_source(src).unwrap(), src);
}

#[test]
fn a_bad_unit_is_refused() {
    for unit in ["2", "m^0", "m s", "m/", "m^1.5", "1"] {
        assert!(parse(&format!("let x: num[{unit}] = 1")).is_err(), "num[{unit}] parsed");
    }
}

#[test]
fn a_type_parameter_takes_the_lit_bound() {
    let src = "fn f[F: lit](x: F) -> F {\n  return x\n}\n";
    assert_eq!(format_source(src).unwrap(), src);
}
