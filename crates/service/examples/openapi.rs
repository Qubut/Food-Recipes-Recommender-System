//! Prints the OpenAPI document the web client is generated from.

fn main() {
    let document = service::document().to_pretty_json();
    println!("{}", document.expect("the document is plain data"));
}
