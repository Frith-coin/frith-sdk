//! Pool listings through a running node, as an application would use them: pools NODE_DIR
use frith_sdk::{Node, Result};

#[tokio::main]
async fn main() -> Result<()> {
    let dir = std::env::args().nth(1);
    let node = Node::open(dir.ok_or(frith_sdk::Error::Invalid("pools NODE_DIR"))?)?;
    for p in node.pools().await? {
        let fee = f64::from(p.terms.fee_ppm) / 10_000.0;
        println!(
            "{} {} {} {fee}% {}",
            p.status, p.name, p.terms.scheme, p.address
        );
        if let Some(c) = p.next {
            println!(
                "  {}% from {}",
                f64::from(c.terms.fee_ppm) / 10_000.0,
                c.from
            );
        }
    }
    Ok(())
}
