# frith-sdk

A Rust library and a command-line tool for building on Frith. Not independently audited.
`frith-sdk --help` lists every command.

## Take and send payments

    frith-sdk init shop                      make a wallet; write down its 36 words
    frith-node --datadir shop                run its node
    frith-sdk ctl shop address               address to be paid at
    frith-sdk ctl shop json received 0       payments received, as JSON
    frith-sdk ctl shop pay ADDRESS 1.5       show a payment and its code
    frith-sdk ctl shop confirm CODE          send it

The wallet password is read from `FRITH_PASSWORD`.

## Sign offline

    frith-sdk watch cold hot                                   hot can see but not spend
    frith-sdk ctl hot request plan.frq pay ADDRESS 1.5
    frith-sdk sign cold plan.frq signed.frt                    show the payment and its code
    frith-sdk sign cold plan.frq signed.frt CODE               sign it
    frith-sdk ctl hot submit signed.frt

## Rust

```rust
let node = frith_sdk::Node::open("hot")?;
let plan = node.plan(&[("ADDRESS", 150_000_000)]).await?; // 1.5 coins
let signer = frith_sdk::Signer::open("cold", password)?;
let reviewed = plan.review(&signer)?;
println!("{}", reviewed.review());
let signed = signer.sign(reviewed.authorize(code)?)?;
node.submit(&signed).await?;
```

More in [SDK.md](https://github.com/Frith-coin/frith-node/blob/main/docs/SDK.md) and, for exchanges,
[EXCHANGE_INTEGRATION.md](https://github.com/Frith-coin/frith-node/blob/main/docs/EXCHANGE_INTEGRATION.md).

## Build

```sh
cargo build --release --locked
```

Windows needs GCC on `PATH`. Linux needs a C compiler, pkg-config and `libssl-dev`. Shared
code and documents are in [frith-node](https://github.com/Frith-coin/frith-node).

## License

MIT. [Credits](CREDITS.md), [third-party licenses](THIRD_PARTY_LICENSES.txt).
