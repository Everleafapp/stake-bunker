//! bunker-tool: the off-chain side of the Stake Bunker. It prints JSON; it never sends anything.
//!
//!   bunker-tool keys      --seed-file F [--epoch N]
//!   bunker-tool init-data --cluster HEX --root HEX --pub-seed HEX --delay SECONDS
//!   bunker-tool address   --program P --cluster HEX --root HEX --pub-seed HEX --delay SECONDS
//!   bunker-tool sign      --seed-file F --epoch N --leaf L --expires UNIX --program P --bunker B --cluster HEX
//!                         --action withdraw|set-lockup|authorize-withdrawer|cancel|rotate
//!                         [--stake S] [--recipient R --lamports N] [--unix T] [--lockup-epoch E] [--custodian C]
//!                         [--new-withdrawer W] [--new-root HEX]
//!
//! The seed file holds the 32-byte secret as hex; keep it offline. The tool does not track used leaves: never sign
//! two different actions with one leaf.

use std::collections::HashMap;
use std::str::FromStr;

use solana_program::pubkey::Pubkey;
use stake_bunker::digest::{digest, Action, Signed, LOCKUP_CUSTODIAN, LOCKUP_EPOCH, LOCKUP_UNIX};
use stake_bunker::instruction::{init_data, signed_data};
use stake_bunker::signer::{pub_seed_of, tree_key};
use stake_bunker::state::{bunker_id, BUNKER_SEED};

type Args = HashMap<String, String>;

fn parse(args: &[String]) -> Result<Args, String> {
    let mut m = HashMap::new();
    let mut i = 0;
    while i < args.len() {
        let k = args[i]
            .strip_prefix("--")
            .ok_or_else(|| format!("unexpected argument {}", args[i]))?;
        let v = args
            .get(i + 1)
            .ok_or_else(|| format!("--{k} needs a value"))?;
        m.insert(k.to_string(), v.clone());
        i += 2;
    }
    Ok(m)
}

fn get<'a>(a: &'a Args, k: &str) -> Result<&'a str, String> {
    a.get(k)
        .map(|s| s.as_str())
        .ok_or_else(|| format!("missing --{k}"))
}

fn hex32(s: &str) -> Result<[u8; 32], String> {
    let v = hex::decode(s.trim().trim_start_matches("0x")).map_err(|e| format!("bad hex: {e}"))?;
    v.try_into()
        .map_err(|_| "expected 32 bytes of hex".to_string())
}

fn key(a: &Args, k: &str) -> Result<[u8; 32], String> {
    Pubkey::from_str(get(a, k)?)
        .map(|p| p.to_bytes())
        .map_err(|e| format!("bad --{k}: {e}"))
}

fn num<T: FromStr>(a: &Args, k: &str) -> Result<T, String> {
    get(a, k)?
        .parse()
        .map_err(|_| format!("--{k} is not a number"))
}

fn seed(a: &Args) -> Result<[u8; 32], String> {
    hex32(
        &std::fs::read_to_string(get(a, "seed-file")?)
            .map_err(|e| format!("cannot read the seed file: {e}"))?,
    )
}

fn run(argv: &[String]) -> Result<String, String> {
    let cmd = argv
        .first()
        .ok_or("no command (keys, init-data, address, sign)")?;
    let a = parse(&argv[1..])?;
    match cmd.as_str() {
        "keys" => {
            let s = seed(&a)?;
            let epoch = a
                .get("epoch")
                .map(|e| e.parse::<u32>())
                .transpose()
                .map_err(|_| "bad --epoch")?
                .unwrap_or(0);
            let tree = tree_key(s, epoch).build();
            Ok(format!(
                "{{\"epoch\":{epoch},\"root\":\"{}\",\"pub_seed\":\"{}\"}}",
                hex::encode(tree.root()),
                hex::encode(pub_seed_of(&s))
            ))
        }
        "init-data" => {
            let d = init_data(
                &hex32(get(&a, "cluster")?)?,
                &hex32(get(&a, "root")?)?,
                &hex32(get(&a, "pub-seed")?)?,
                num(&a, "delay")?,
            );
            Ok(format!("{{\"data\":\"{}\"}}", hex::encode(d)))
        }
        "address" => {
            let program = Pubkey::new_from_array(key(&a, "program")?);
            let id = bunker_id(
                &hex32(get(&a, "cluster")?)?,
                &hex32(get(&a, "root")?)?,
                &hex32(get(&a, "pub-seed")?)?,
                num(&a, "delay")?,
            );
            let (pda, _) = Pubkey::find_program_address(&[BUNKER_SEED, &id], &program);
            Ok(format!(
                "{{\"bunker\":\"{pda}\",\"bunker_id\":\"{}\"}}",
                hex::encode(id)
            ))
        }
        "sign" => {
            let s = seed(&a)?;
            let epoch: u32 = num(&a, "epoch")?;
            let signed = Signed {
                leaf: num(&a, "leaf")?,
                expires_at: num(&a, "expires")?,
            };
            let action = match get(&a, "action")? {
                "withdraw" => Action::ApproveWithdraw {
                    stake: key(&a, "stake")?,
                    recipient: key(&a, "recipient")?,
                    lamports: num(&a, "lamports")?,
                },
                "set-lockup" => {
                    let mut flags = 0;
                    let unix = match a.get("unix") {
                        Some(v) => {
                            flags |= LOCKUP_UNIX;
                            v.parse().map_err(|_| "bad --unix")?
                        }
                        None => 0,
                    };
                    let epoch = match a.get("lockup-epoch") {
                        Some(v) => {
                            flags |= LOCKUP_EPOCH;
                            v.parse().map_err(|_| "bad --lockup-epoch")?
                        }
                        None => 0,
                    };
                    let custodian = if a.contains_key("custodian") {
                        flags |= LOCKUP_CUSTODIAN;
                        key(&a, "custodian")?
                    } else {
                        [0u8; 32]
                    };
                    if flags == 0 {
                        return Err("set-lockup needs --unix, --lockup-epoch or --custodian".into());
                    }
                    Action::ApproveSetLockup {
                        stake: key(&a, "stake")?,
                        flags,
                        unix,
                        epoch,
                        custodian,
                    }
                }
                "authorize-withdrawer" => Action::ApproveAuthorizeWithdrawer {
                    stake: key(&a, "stake")?,
                    new_withdrawer: key(&a, "new-withdrawer")?,
                },
                "cancel" => Action::Cancel,
                "rotate" => Action::Rotate {
                    new_root: hex32(get(&a, "new-root")?)?,
                },
                other => return Err(format!("unknown action {other}")),
            };
            let d = digest(
                &hex32(get(&a, "cluster")?)?,
                &key(&a, "program")?,
                &key(&a, "bunker")?,
                epoch,
                &signed,
                &action,
            );
            let proof = tree_key(s, epoch).build().prove(signed.leaf, &d);
            Ok(format!(
                "{{\"digest\":\"{}\",\"data\":\"{}\"}}",
                hex::encode(d),
                hex::encode(signed_data(&signed, &proof, &action))
            ))
        }
        other => Err(format!("unknown command {other}")),
    }
}

fn main() {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    match run(&argv) {
        Ok(out) => println!("{out}"),
        Err(e) => {
            eprintln!("bunker-tool: {e}");
            std::process::exit(2);
        }
    }
}
