use groovylint_core::SourceFile;
use groovylint_semantics::facts::{FactPlan, collect};
use groovylint_syntax::parser::parse;

#[test]
fn overloads_with_the_same_arity_have_distinct_ids() {
    let source = SourceFile::new(
        "Foo.groovy",
        "package com.acme\nclass Foo {\n  void run(String value) {}\n  void run(Integer value) {}\n}\n",
    );
    let parsed = parse(source.text()).expect("parse");
    let facts = collect(source.path(), "app", &parsed.script);
    let ids: Vec<_> = facts.classes[0]
        .methods
        .iter()
        .map(groovylint_semantics::MethodFact::id)
        .collect();
    assert_eq!(ids.len(), 2);
    assert_ne!(ids[0], ids[1]);
    assert_eq!(facts.classes[0].methods[0].parameter_types, vec!["String"]);
    assert_eq!(facts.classes[0].methods[1].parameter_types, vec!["Integer"]);
}

#[test]
fn symbols_and_references_are_separate_projections() {
    let source = SourceFile::new(
        "Foo.groovy",
        "package com.acme\nclass Foo {\n  String value\n}\n",
    );
    let parsed = parse(source.text()).expect("parse");
    let facts = collect(source.path(), "app", &parsed.script);
    let symbols = facts.symbols();
    let references = facts.reference_facts();
    assert_eq!(symbols.classes.len(), 1);
    assert_eq!(references.references.len(), 1);
    assert!(FactPlan::SYMBOLS.contains(FactPlan::CLASSES));
    assert!(!FactPlan::SYMBOLS.contains(FactPlan::REFERENCES));
}
