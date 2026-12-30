//! Rust SDK for applications that receive and pay frith through a node they run.
//!
//! A payment passes through four types, and only the last can be broadcast:
//!
//! 1. [`Unsigned`]: a plan made by a node, which may hold a watch-only wallet. It names
//!    the notes to spend, the recipients and the fee.
//! 2. [`Reviewed`]: the plan checked against the signing wallet. Change must return to
//!    that wallet, and the network must match. Its [`Review`] is what a person should
//!    read: recipients, amounts, fee, total, network and a short code.
//! 3. [`Authorized`]: the reviewed plan after the person typed back that code. The code
//!    is a hash of the plan's exact bytes, so a plan swapped after review is refused.
//! 4. [`Proven`]: the signed, proven transaction, checked against the network's rules
//!    before it leaves the signer.
//!
//! No step changes a destination, amount or fee after review, and there is no
//! unshielded payment or classical-signature path. The spending key stays inside a
//! [`Signer`], which never prints or serializes it.
//!
//! [`Node`] speaks to a running node over its control channel: the same post-quantum
//! channel as the rest of the network, on the node's own machine, with the role of the
//! control key the application holds (read, wallet or admin).
#![forbid(unsafe_code)]
use frith_core::{
    Hash, decode, encode, hex,
    params::Params,
    tx::Tx,
    unhex,
    wallet::{Address, Request, Secrets, Short, Wallet},
};
use serde::Deserialize;
use serde_json::Value;
use std::{
    fmt,
    path::{Path, PathBuf},
};

pub use frith_core::wallet::{Error as WalletError, Origin};

#[derive(Debug)]
pub enum Error {
    /// The node refused the command or could not be reached.
    Node(String),
    /// The plan or transaction is malformed, or for another network.
    Invalid(&'static str),
    /// The signing wallet refused the plan.
    Wallet(WalletError),
    /// The confirmation code does not match the reviewed plan.
    Code,
    Io(std::io::Error),
}
impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Error::Node(e) => write!(f, "node: {e}"),
            Error::Invalid(e) => write!(f, "invalid: {e}"),
            Error::Wallet(e) => write!(f, "wallet refused: {e}"),
            Error::Code => write!(f, "the code is for another plan"),
            Error::Io(e) => write!(f, "{e}"),
        }
    }
}
impl std::error::Error for Error {}
impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Error::Io(e)
    }
}
impl From<WalletError> for Error {
    fn from(e: WalletError) -> Self {
        Error::Wallet(e)
    }
}
pub type Result<T> = std::result::Result<T, Error>;

/// Base units as the decimal coins that the node's commands read.
fn coins(v: u64) -> String {
    format!("{}.{:08}", v / 100_000_000, v % 100_000_000)
}

/// The transaction id in a node's answer to a command that broadcasts.
fn sent(v: &Value) -> Result<String> {
    v.get("sent")
        .and_then(|s| s.get(0))
        .and_then(Value::as_str)
        .map(str::to_string)
        .ok_or(Error::Invalid("the node did not report the transaction"))
}

/// A node's state, as its `status` command reports it.
#[derive(Clone, Debug, Deserialize)]
pub struct Status {
    pub synced: bool,
    pub height: u64,
    pub network: String,
    pub min_fee: u64,
    /// What this node's wallet pays now: more than the minimum while blocks are full, but
    /// never more than 50 times it.
    pub suggested_fee: u64,
    /// The fee that puts a payment in the next block if nobody offers more meanwhile: the
    /// minimum unless a whole block of payments is already waiting.
    pub next_fee: u64,
    /// False for a watch-only wallet, whose payments are signed by a [`Signer`].
    pub can_sign: bool,
    /// Slow mining, competing branches and other conditions that call for more care.
    pub warnings: Vec<String>,
    #[serde(flatten)]
    pub other: serde_json::Map<String, Value>,
}
/// A payment the node's wallet received. Amounts are in base units, 100,000,000 a coin.
#[derive(Clone, Debug, Deserialize)]
pub struct Received {
    pub amount: u64,
    pub height: u64,
    pub depth: u64,
    /// True once the payment is buried under enough work and no competing branch holds it.
    #[serde(rename = "final")]
    pub settled: bool,
    pub held_by_competing_branch: bool,
    /// The transaction id, or none for mining rewards and allocations.
    pub tx: Option<String>,
    pub index: Option<u8>,
    /// The reference in the address the payer used; 0 if it had none.
    pub reference: u64,
    /// The payer, revealed only in payments to exchange addresses.
    pub sender: Option<String>,
    /// The payer is an exchange wallet; exchanges credit only such deposits.
    #[serde(default)]
    pub from_exchange_wallet: bool,
    pub kind: String,
    /// Which receiving address was paid: 0 is the main one.
    #[serde(default)]
    pub address_index: u32,
}
/// A payment the node's wallet made, once a block holds it. Amounts are in base units.
#[derive(Clone, Debug, Deserialize)]
pub struct Sent {
    pub tx: String,
    pub height: u64,
    /// What left the wallet besides the fee; 0 for a payment to itself.
    pub amount: u64,
    pub fee: u64,
}
/// A payment the node's wallet made that no block has yet. Amounts are in base units.
#[derive(Clone, Debug, Deserialize)]
pub struct Sending {
    pub tx: String,
    /// None for a payment planned before the node restarted and signed elsewhere, which
    /// [`Node::plan_faster`] cannot make again.
    pub amount: Option<u64>,
    pub fee: u64,
    /// When it was made (unix time).
    pub time: u64,
    /// It publishes the wallet's address.
    pub publishes: bool,
    /// `waiting` for a block; `held` in the wallet until the network has room; or
    /// `dropped`, when no block took it and its coins are spendable again.
    pub state: String,
    /// For `waiting`: full blocks of payments that offer as much or more.
    pub blocks_before: Option<u64>,
}
/// What a node knows about an address.
#[derive(Clone, Debug, Deserialize)]
pub struct Validation {
    pub valid: bool,
    #[serde(default)]
    pub exchange: bool,
    #[serde(default)]
    pub short: bool,
    /// For short addresses: whether the full address is published.
    #[serde(default)]
    pub published: bool,
    /// The full address a short one stands for.
    pub address: Option<String>,
    #[serde(flatten)]
    pub other: serde_json::Map<String, Value>,
}

/// What a pool charges and whom it pays.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct PoolTerms {
    /// Parts per million.
    pub fee_ppm: u32,
    /// `PpsPlus`, `Pplns` or `Solo`.
    pub scheme: String,
    /// Recent shares that divide a reward (PPLNS) or its fees (PPS+).
    pub window: u32,
    /// Owner code the fee is paid to.
    pub operator: String,
    /// Shares are this many doublings easier than a block; none from a node before 0.1.5.
    pub ease: Option<u32>,
}
/// New terms a pool has announced, and when they apply (unix time).
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct PoolChange {
    pub from: u64,
    pub terms: PoolTerms,
}
/// A public pool, from its own signed listing. The node has checked the signature; the
/// name, height and worker count are the pool's word.
#[derive(Clone, Debug, Deserialize)]
pub struct Pool {
    pub id: String,
    /// `ID@HOST:PORT`, as miners give it.
    pub address: String,
    pub servers: Vec<String>,
    pub name: String,
    /// `ACTIVE`, `STALE` or `OFFLINE`, by how recently the listing was renewed.
    pub status: String,
    pub lanes: Vec<u8>,
    pub terms: PoolTerms,
    pub policy_version: u32,
    /// When the current terms took effect (unix time).
    pub since: u64,
    pub expires: u64,
    pub height: u64,
    pub workers: u32,
    pub software: String,
    pub next: Option<PoolChange>,
}
fn plan_words(payments: &[(&str, u64)]) -> Vec<String> {
    let mut words = vec!["request".to_string(), "pay-many".to_string()];
    for (a, v) in payments {
        words.extend([a.to_string(), coins(*v)]);
    }
    words
}

/// A running node, reached through its control channel.
pub struct Node {
    dir: PathBuf,
}
impl Node {
    /// `dir` holds the node's `control.txt` and one of its control keys.
    pub fn open(dir: impl AsRef<Path>) -> Result<Self> {
        let dir = dir.as_ref().to_path_buf();
        if !dir.join("control.txt").exists() {
            return Err(Error::Invalid(
                "no node has run in this directory: start one with frith-node, or name another",
            ));
        }
        Ok(Self { dir })
    }
    /// Runs one command and returns its JSON answer.
    pub async fn command(&self, words: &[&str]) -> Result<Value> {
        let mut sent = vec!["json".to_string()];
        sent.extend(words.iter().map(|w| w.to_string()));
        let reply = frith_node::cli::ask(&self.dir, &sent)
            .await
            .map_err(|e| Error::Node(e.to_string()))?;
        if let Some(e) = reply.strip_prefix("error: ") {
            return Err(Error::Node(e.to_string()));
        }
        let v: Value = serde_json::from_str(&reply).map_err(|_| Error::Node(reply.clone()))?;
        match v.get("error").and_then(Value::as_str) {
            Some(e) => Err(Error::Node(e.to_string())),
            None => Ok(v),
        }
    }
    async fn typed<T: for<'a> Deserialize<'a>>(&self, words: &[&str]) -> Result<T> {
        serde_json::from_value(self.command(words).await?)
            .map_err(|_| Error::Invalid("unexpected answer from the node"))
    }
    pub async fn status(&self) -> Result<Status> {
        self.typed(&["status"]).await
    }
    /// Payments received at or above `height`.
    pub async fn received(&self, height: u64) -> Result<Vec<Received>> {
        self.typed(&["received", &height.to_string()]).await
    }
    /// Payments the node's wallet made at or above `height`.
    pub async fn sent(&self, height: u64) -> Result<Vec<Sent>> {
        self.typed(&["sent", &height.to_string()]).await
    }
    /// Payments the node's wallet made that no block has yet, oldest first.
    pub async fn sending(&self) -> Result<Vec<Sending>> {
        self.typed(&["sending"]).await
    }
    pub async fn validate(&self, address: &str) -> Result<Validation> {
        self.typed(&["validate", address]).await
    }
    /// Public pools, active ones first, then by fee.
    pub async fn pools(&self) -> Result<Vec<Pool>> {
        self.typed(&["pools"]).await
    }
    /// Plans a payment to each `(address, amount)`, in base units; short addresses must be published.
    /// The planned notes stay reserved for 72 blocks or until [`Node::release`].
    pub async fn plan(&self, payments: &[(&str, u64)]) -> Result<Unsigned> {
        let words = plan_words(payments);
        let refs: Vec<&str> = words.iter().map(String::as_str).collect();
        self.planned(&refs).await
    }
    /// [`Node::plan`] with a fee of the caller's choice, such as [`Status::next_fee`].
    pub async fn plan_with_fee(&self, payments: &[(&str, u64)], fee: u64) -> Result<Unsigned> {
        let mut words = plan_words(payments);
        words.extend(["fee".to_string(), coins(fee)]);
        let refs: Vec<&str> = words.iter().map(String::as_str).collect();
        self.planned(&refs).await
    }
    /// Plans a payment from [`Node::sending`] again, at a fee that gets it into the next
    /// block. Both spend the same coins, so only one of the two can ever count.
    pub async fn plan_faster(&self, tx: &str) -> Result<Unsigned> {
        self.planned(&["request", "faster", tx]).await
    }
    async fn planned(&self, words: &[&str]) -> Result<Unsigned> {
        let v = self.command(words).await?;
        let bytes = v.get("request").and_then(Value::as_str).and_then(unhex);
        Unsigned::from_bytes(bytes.ok_or(Error::Invalid("the node returned no plan"))?)
    }
    /// A new receiving address, sharing no visible part with the wallet's others; payments
    /// to it report its index in [`Received::address_index`].
    pub async fn new_address(&self) -> Result<String> {
        let v = self.command(&["address", "new"]).await?;
        v.get("address")
            .and_then(Value::as_str)
            .map(str::to_string)
            .ok_or(Error::Invalid("the node issued no address"))
    }
    /// Plans publishing the signing wallet's address, so its short form resolves.
    pub async fn plan_publish(&self) -> Result<Unsigned> {
        self.planned(&["request", "publish"]).await
    }
    /// Broadcasts a signed transaction and returns its id. While the network is full it
    /// waits in the node, which sends it as soon as there is room; [`Node::sending`] tells.
    /// The answer to the same `submit` by [`Node::command`] has a `warning` when the node
    /// could not save its record of the payment, which a restart would then forget.
    pub async fn submit(&self, tx: &Proven) -> Result<String> {
        sent(&self.command(&["submit", &hex(&tx.bytes())]).await?)
    }
    /// Pays received amounts of this node's wallet together, so that one payment can then
    /// spend `amount`, and returns the ids. A payment spends two of them at most. Call it
    /// again after each block until it sends nothing.
    pub async fn join(&self, amount: u64) -> Result<Vec<String>> {
        let v = self.command(&["join", &coins(amount)]).await?;
        let ids = v.get("sent").and_then(Value::as_array);
        let text = |id: &Value| id.as_str().map(str::to_string);
        ids.and_then(|ids| ids.iter().map(text).collect())
            .ok_or(Error::Invalid("the node did not say what it sent"))
    }
    /// Frees notes held by plans that will not be signed, and says how many.
    pub async fn release(&self) -> Result<u64> {
        let v = self.command(&["release"]).await?;
        v.get("released")
            .and_then(Value::as_u64)
            .ok_or(Error::Invalid("the node did not say what it released"))
    }
}

/// A payment plan nobody has checked yet.
#[derive(Clone, Debug)]
pub struct Unsigned {
    request: Request,
    bytes: Vec<u8>,
}
impl Unsigned {
    /// Reads a plan file, as written by `frith-sdk request`.
    pub fn from_bytes(bytes: Vec<u8>) -> Result<Self> {
        let request = decode(&bytes).ok_or(Error::Invalid("not a payment plan"))?;
        Ok(Self { request, bytes })
    }
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }
    /// Checks the plan against the wallet that will sign it.
    pub fn review(self, signer: &Signer) -> Result<Reviewed> {
        if self.request.chain != signer.params.chain_id() {
            return Err(Error::Invalid("the plan is for another network"));
        }
        let to = signer.wallet.recipients(&self.request)?;
        let total = to
            .iter()
            .try_fold(self.request.fee, |s, (_, v)| s.checked_add(*v))
            .ok_or(Error::Invalid("the amounts are impossible"))?;
        let review = Review {
            to,
            fee: self.request.fee,
            total,
            network: signer.params.name.to_string(),
            publishes: !self.request.publish.is_empty(),
            code: signer.wallet.secrets.sign_code(&self.bytes),
        };
        Ok(Reviewed {
            unsigned: self,
            review,
        })
    }
}

/// What a person must see before a payment is authorized.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Review {
    /// Recipients other than the signing wallet's own change.
    pub to: Vec<(Address, u64)>,
    pub fee: u64,
    /// Amounts to recipients plus the fee.
    pub total: u64,
    pub network: String,
    /// The payment publishes the wallet's own address, for its short form.
    pub publishes: bool,
    /// Eight hex digits the person types back to authorize this exact plan.
    pub code: String,
}
impl fmt::Display for Review {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        for (a, v) in &self.to {
            writeln!(f, "to       {a}")?;
            let tells = if a.exchange {
                "  (tells that exchange, and nobody else, who paid)"
            } else {
                ""
            };
            writeln!(f, "amount   {}{tells}", coins(*v))?;
        }
        if self.publishes {
            writeln!(f, "publishes this wallet's address")?;
        }
        writeln!(f, "fee      {}", coins(self.fee))?;
        writeln!(f, "total    {}", coins(self.total))?;
        write!(f, "network  {}, code {}", self.network, self.code)
    }
}

/// A plan checked against its signer, waiting for a person's confirmation.
#[derive(Clone, Debug)]
pub struct Reviewed {
    unsigned: Unsigned,
    review: Review,
}
impl Reviewed {
    pub fn review(&self) -> &Review {
        &self.review
    }
    /// Takes the code the person typed after reading [`Reviewed::review`].
    pub fn authorize(self, code: &str) -> Result<Authorized> {
        if code.trim() != self.review.code {
            return Err(Error::Code);
        }
        Ok(Authorized(self))
    }
}

/// A plan a person confirmed; only a [`Signer`] can turn it into a transaction.
#[derive(Clone, Debug)]
pub struct Authorized(Reviewed);

/// A signed and proven transaction, checked against the network's rules.
#[derive(Clone, Debug)]
pub struct Proven {
    tx: Tx,
    id: Hash,
}
impl Proven {
    /// Reads and checks a transaction file, as written by `frith-sdk sign`.
    pub fn from_bytes(bytes: &[u8], params: &Params) -> Result<Self> {
        let tx: Tx = decode(bytes).ok_or(Error::Invalid("not a transaction"))?;
        Self::checked(tx, params)
    }
    fn checked(tx: Tx, params: &Params) -> Result<Self> {
        let chain = params.chain_id();
        tx.check(params, &chain)
            .map_err(|_| Error::Invalid("the transaction breaks the network's rules"))?;
        let id = tx.id(&chain);
        Ok(Self { tx, id })
    }
    pub fn bytes(&self) -> Vec<u8> {
        encode(&self.tx)
    }
    pub fn id(&self) -> String {
        hex(&self.id.0)
    }
    pub fn fee(&self) -> u64 {
        self.tx.fee
    }
}

/// The wallet that holds the spending key. Keep it on a machine without a network for
/// large balances; plans and signed transactions travel to and from it as files.
pub struct Signer {
    wallet: Wallet,
    params: Params,
    address: Address,
}
impl fmt::Debug for Signer {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(
            f,
            "Signer {{ network: {}, keys: hidden }}",
            self.params.name
        )
    }
}
impl Signer {
    /// Opens the wallet file in `dir` with its password, for the network in
    /// `dir/network.txt`.
    pub fn open(dir: impl AsRef<Path>, password: &[u8]) -> Result<Self> {
        let dir = dir.as_ref();
        let params = frith_node::cli::load_params(dir, false)?;
        Self::open_for(dir, password, params)
    }
    /// As [`Signer::open`], with the network given.
    pub fn open_for(dir: impl AsRef<Path>, password: &[u8], params: Params) -> Result<Self> {
        let bytes = std::fs::read(dir.as_ref().join(frith_node::cli::WALLET))?;
        let secrets = Secrets::unlock(&bytes, password)
            .ok_or(Error::Invalid("wrong password or damaged wallet"))?;
        Self::new(secrets, params)
    }
    /// Refuses a watch-only copy, which has no key to sign with.
    pub fn new(secrets: Secrets, params: Params) -> Result<Self> {
        if secrets.spend.is_none() {
            return Err(WalletError::KeyMissing.into());
        }
        let address = secrets.address()?;
        let wallet = Wallet::new(secrets, &params)?;
        Ok(Self {
            wallet,
            params,
            address,
        })
    }
    pub fn address(&self) -> &Address {
        &self.address
    }
    /// The 53-character form, usable once the address is published.
    pub fn short(&self) -> Short {
        self.address.short()
    }
    pub fn params(&self) -> &Params {
        &self.params
    }
    /// Proves and signs an authorized plan. Notes the plan spends are taken as stated;
    /// the result is checked against the network's rules before it is returned.
    pub fn sign(&self, plan: Authorized) -> Result<Proven> {
        let r = &plan.0.unsigned.request;
        let tx = self.wallet.sign_request(&self.params, r)?;
        Proven::checked(tx, &self.params)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_plan_names_amounts_in_coins() {
        let words = plan_words(&[("frx1a", 25_000_000), ("frx1b", 300_000_001)]);
        let sent = ["request", "pay-many", "frx1a", "0.25000000", "frx1b"];
        assert_eq!(words[..5], sent);
        assert_eq!(words[5], "3.00000001");
    }
    #[test]
    fn a_watch_only_copy_is_no_signer() {
        let (full, p) = (Secrets::generate(), Params::test([Hash::ZERO; 3]));
        let refused = Signer::new(full.watch_only(), p.clone()).err();
        assert!(matches!(
            refused,
            Some(Error::Wallet(WalletError::KeyMissing))
        ));
        assert!(Signer::new(full, p).is_ok());
    }
    /// A node before this field was added still answers.
    #[test]
    fn pool_terms_are_read_with_and_without_the_share_difficulty() {
        let mut terms = serde_json::json!({
            "fee_ppm": 0, "scheme": "Solo", "window": 1, "operator": "aa",
        });
        let read = |v: &Value| serde_json::from_value::<PoolTerms>(v.clone()).unwrap();
        assert_eq!(read(&terms).ease, None);
        terms["ease"] = 6.into();
        assert_eq!(read(&terms).ease, Some(6));
    }
    /// The answer as `docs/EXCHANGE_INTEGRATION.md` gives it.
    #[test]
    fn received_payments_are_read_as_the_node_writes_them() {
        let answer = serde_json::json!([
            { "tx": "3f", "index": 0, "reference": 42, "sender": "9a", "kind": "deposit",
              "address_index": 1, "amount": 5, "height": 7, "depth": 2, "advised_depth": 10,
              "final": false, "held_by_competing_branch": false, "spent": false },
            { "tx": null, "index": null, "reference": 0, "sender": null, "kind": "reward",
              "address_index": 0, "amount": 5, "height": 7, "depth": 2, "advised_depth": 10,
              "final": true, "held_by_competing_branch": false, "spent": true },
        ]);
        let r: Vec<Received> = serde_json::from_value(answer).unwrap();
        assert_eq!((r[0].reference, r[0].amount), (42, 5));
        assert!(r[1].tx.is_none() && r[1].settled);
    }
}
