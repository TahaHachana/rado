use std::process::Command;

#[test]
fn version_names_the_command() {
    let out = Command::new(env!("CARGO_BIN_EXE_rado"))
        .arg("--version")
        .output()
        .unwrap();
    assert!(out.status.success());
    assert_eq!(
        String::from_utf8(out.stdout).unwrap().trim(),
        concat!("rado ", env!("CARGO_PKG_VERSION"))
    );
}

#[test]
fn bad_arguments_exit_with_2() {
    let out = Command::new(env!("CARGO_BIN_EXE_rado"))
        .arg("--nonsense")
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
}
