//! A payment through every SDK stage, with the plan made by a watch-only wallet.
use frith_core::{
    chain::{Accepted, Chain},
    encode,
    params::{LANES, Params},
    pow::Hasher,
    tx::Block,
    wallet::{Secrets, View, Wallet},
};
use frith_sdk::{Error, Proven, Signer, Unsigned};

fn mine(c: &mut Chain, txs: &[frith_core::tx::Tx]) {
    let miner = Secrets::generate().address().unwrap().owner;
    let t = c.header(&c.tip()).unwrap().time + c.params().spacing;
    let lane = (c.height() % LANES as u64) as u8;
    let mut b: Block = c.template(lane, txs, t, &|r| vec![(miner, r)]).unwrap();
    let (p, seed) = (c.params().clone(), c.next_seed());
    let mut h = Hasher::new(p.pow, false);
    while h.hash(b.header.lane, &seed, &encode(&b.header)).unwrap() > b.header.target {
        b.header.nonce += 1;
    }
    assert!(matches!(c.accept(&b, 2_000_000), Ok(Accepted::Best { .. })));
}
fn scan(c: &Chain, s: &Secrets) -> Wallet {
    let mut w = Wallet::new(s.clone(), c.params()).unwrap();
    for h in 1..=c.height() {
        let b = c.block(&c.at(h).unwrap()).unwrap().unwrap();
        w.scan(c.params(), &b, &c.state.tree, c.leaves_added(h));
    }
    w
}

#[test]
fn a_plan_is_reviewed_authorized_signed_and_checked() {
    let founder = Secrets::generate();
    let other = || Secrets::generate().address().unwrap().owner;
    let p = Params::test([founder.address().unwrap().owner, other(), other()]);
    let mut chain = Chain::memory(p.clone()).unwrap();
    for _ in 0..4 {
        mine(&mut chain, &[]);
    }
    let watch = scan(&chain, &founder.watch_only());
    let bob = Secrets::generate().address().unwrap();
    let view = View {
        params: chain.params(),
        tree: &chain.state.tree,
        spent: &|n| chain.state.is_spent(n),
    };
    let request = watch.pay_request(&view, &[(bob.clone(), 500)], 10).unwrap();
    let plan = Unsigned::from_bytes(encode(&request)).unwrap();

    let signer = Signer::new(founder.clone(), p.clone()).unwrap();
    assert!(!format!("{signer:?}").contains(&format!("{:?}", founder.view)));
    // A signer for another wallet refuses: the change would go to a stranger.
    let stranger = Signer::new(Secrets::generate(), p.clone()).unwrap();
    assert!(matches!(
        plan.clone().review(&stranger),
        Err(Error::Wallet(_))
    ));

    let reviewed = plan.review(&signer).unwrap();
    let review = reviewed.review().clone();
    assert_eq!(review.to, vec![(bob.clone(), 500)]);
    assert_eq!((review.fee, review.total), (10, 510));
    assert_eq!(review.code.len(), 8);
    assert!(review.to_string().contains(&bob.to_string()));
    assert!(matches!(
        reviewed.clone().authorize("00000000"),
        Err(Error::Code)
    ));

    let proven = signer
        .sign(reviewed.authorize(&review.code).unwrap())
        .unwrap();
    assert_eq!(proven.fee(), 10);
    // The file a signer writes reads back as the same checked transaction.
    let again = Proven::from_bytes(&proven.bytes(), &p).unwrap();
    assert_eq!(again.id(), proven.id());
    let mut bad = proven.bytes();
    let last = bad.len() - 1;
    bad[last] ^= 1;
    assert!(Proven::from_bytes(&bad, &p).is_err());

    let tx = frith_core::decode(&proven.bytes()).unwrap();
    mine(&mut chain, &[tx]);
    let left = scan(&chain, &founder).balance(&|n| chain.state.is_spent(n));
    assert_eq!(left, frith_core::params::ALLOCATIONS[0] / 2 - 510);
}
