fn main() {
    print!(
        "{}",
        qubit_worker_example::router()
            .as_codegen()
            .generate_type(qubit::TypeScript::new())
            .unwrap()
    );
}
