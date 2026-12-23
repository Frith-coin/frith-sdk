# frith-sdk

Build a shop, a payment service or an exchange on Frith. It is a Rust library and a command-line
tool. Not independently audited.

- Take payments and see when each one is final.
- Pay one person, or fifteen in one transaction.
- Give every customer their own deposit address.
- Keep the key that spends on a computer that is never online.
- Give a program a key that can only read, or one with a spending limit.
- Connect standard exchange tools through the Mesh (Rosetta) API.

`frith-sdk --help` lists every command.

## Take and send payments

Download it from [Releases](https://github.com/Frith-coin/frith-sdk/releases), unpack it and keep the
files together.

    frith-sdk init shop                      make a wallet; write down its 36 words
    frith-node --datadir shop                run its node
    frith-sdk ctl shop address               address to be paid at
    frith-sdk ctl shop json received 0       payments received, as JSON
    frith-sdk ctl shop pay ADDRESS 1.5       show a payment and its code
    frith-sdk ctl shop confirm CODE          send it

The wallet password is read from `FRITH_PASSWORD`.

Put `json` before a command to get an answer a program can read. Each received payment has its
amount, its number of blocks and `final`. Wait for `final` before you deliver: it is true after ten
blocks, or more for a large amount.

One payment can spend two received amounts. If a larger one is refused, join them first:

    frith-sdk ctl shop join 500              pay small amounts together until 500 can be spent
    frith-sdk ctl shop json join 500         after the next block, again until "sent" is empty

## Give programs only what they need

The node's folder holds three control keys. Copy one of them, with `control.txt` and `network.txt`,
to the program that uses it.

| Key | Allows |
|---|---|
| `control-read.seed` | reading only |
| `control-wallet.seed` | reading and paying, within the limits you set |
| `control.seed` | everything |

Set the limit in `control-wallet.limit`, beside the keys. `50 24` means at most 50 coins in 24 hours.

## What protects a payment

- `pay` sends nothing. It checks the payment against every rule of the network and shows the address,
  the amount, the fee and a code. Only `confirm` with this code sends it, within ten minutes.
- It says when an address was never paid before, or only looks like one that was.
- `frith-sdk ctl shop address new` makes another address. Nobody can tell that two of them belong to
  the same wallet.
- Commands need a control key, and the Mesh API refuses requests that come from a web page.
- Every connection to another computer goes through Tor, with post-quantum encryption inside. Where Tor is
  blocked, it uses the bridges in `bridges.txt`.

## For exchanges

- One wallet for all customers. Each gets an address with a number, and deposits name it.
- Deposits show which exchange wallet paid. Nobody else can see that.
- Pay up to fifteen withdrawals in one transaction, and sign on a computer that is offline.
- `frith-sdk mesh` serves the Mesh (Rosetta) API over Tor.

[EXCHANGE_INTEGRATION.md](https://github.com/Frith-coin/frith-node/blob/main/docs/EXCHANGE_INTEGRATION.md) explains each step.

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

More in [SDK.md](https://github.com/Frith-coin/frith-node/blob/main/docs/SDK.md).

## Update

Stop the node, copy the files of the new download over the old ones and start it again. Folders such as
`shop` hold your wallets, so leave them as they are.

## Report a problem

Open an [issue](https://github.com/Frith-coin/frith-sdk/issues). Say what you did, what happened and
which system you use. Never post your secret words, your password, `wallet.key` or a `.seed`
file. Report security problems privately, on the
[Security](https://github.com/Frith-coin/frith-sdk/security) tab.

## Build

```sh
cargo build --release --locked
```

Windows needs GCC on `PATH`. Linux needs a C compiler, pkg-config and `libssl-dev`. Shared
code and documents are in [frith-node](https://github.com/Frith-coin/frith-node).

## License

MIT. [Credits](CREDITS.md), [third-party licenses](THIRD_PARTY_LICENSES.txt).
