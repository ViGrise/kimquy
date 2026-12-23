//! The `catalog` commands.

use std::path::Path;

use kimquy_catalog::{
  BlockChoice, BlockEntry, CatalogKind, DirectoryEntry, PublisherParams, Record,
};
use kimquy_erasure::CodingParams;
use kimquy_node::locate::Location;
use kimquy_node::{
  CatalogDetails, CatalogEdit, CatalogKeys, CatalogStatus, Catalogs, ControlClient, Given,
  HolderStanding, NewRecovery, Node, RecoveryKey, Reply, Request,
};

use super::args::CatalogCommand;
use super::{absolute, change, error, hex, load_config};

pub fn catalog(store: &Path, config_path: &Path, command: CatalogCommand) -> Result<(), String> {
  let catalogs = Catalogs::open(store).map_err(error)?;
  match command {
    CatalogCommand::Create {
      name,
      contact,
      kind,
      recovery_key_out,
      recovery_key,
      coding,
      block_size,
      healing_threshold,
      audits_per_day,
    } => {
      let coding = coding.as_deref().map(parse_coding).transpose()?;
      let recovery = match (&recovery_key_out, &recovery_key) {
        (Some(out), _) => NewRecovery::File(absolute(out)?),
        (None, Some(kept)) => NewRecovery::Held {
          key: Given::from(kept).key_id().map_err(error)?,
          shown: true,
        },
        (None, None) => return Err("name the file of the recovery key".into()),
      };
      let request = Request::CreateCatalog {
        kind,
        name,
        contact,
        defaults: PublisherParams {
          coding,
          block_size,
          healing_threshold,
          audits_per_holder_per_day: audits_per_day,
          ..PublisherParams::default()
        },
        recovery,
      };
      let Reply::Catalog(id) = change(store, config_path, request)? else {
        return Err("the node sent no catalog".into());
      };
      println!("{id}");
      if let Some(out) = recovery_key_out {
        eprintln!(
          "recovery key written to {}\nmove it to a USB stick or another computer: without it nobody can replace a lost or stolen owner key, or hand the catalog over\nthen check your copy: kimquy catalog check-recovery-key {id} --recovery-key <file>",
          out.display()
        );
      }
      Ok(())
    }
    CatalogCommand::Keys => {
      for one in CatalogKeys::list(store).map_err(error)? {
        println!(
          "{}  {}  {}  {}",
          one.catalog,
          one.role.name(),
          one.key,
          one.name
        );
        if let Some(recovery) = &one.recovery {
          print_recovery(recovery);
        }
      }
      Ok(())
    }
    CatalogCommand::CheckRecoveryKey {
      catalog,
      recovery_key,
    } => {
      CatalogKeys::check_recovery_key(store, catalog, &recovery_key).map_err(error)?;
      eprintln!("this is the recovery key of catalog {catalog}; keep it away from this machine");
      Ok(())
    }
    CatalogCommand::Show { catalog } => {
      let details = CatalogDetails::read(store, catalog)
        .map_err(error)?
        .ok_or("this node does not know the catalog")?;
      print_details(&details);
      Ok(())
    }
    CatalogCommand::Edit {
      catalog,
      name,
      contact,
      description,
      homepage,
      languages,
      coding,
      block_size,
      healing_threshold,
      audits_per_day,
    } => {
      let edit = CatalogEdit {
        name,
        contact,
        description,
        homepage,
        languages: Some(languages).filter(|all| !all.is_empty()),
        defaults: PublisherParams {
          coding: coding.as_deref().map(parse_coding).transpose()?,
          block_size,
          healing_threshold,
          audits_per_holder_per_day: audits_per_day,
          ..PublisherParams::default()
        },
      };
      if edit == CatalogEdit::default() {
        return Err("nothing to change; kimquy catalog edit --help lists the options".into());
      }
      change(store, config_path, Request::EditCatalog { catalog, edit })?;
      eprintln!("catalog {catalog} is changed");
      Ok(())
    }
    CatalogCommand::Lock { catalog } => super::updates::lock(store, config_path, catalog, true),
    CatalogCommand::Unlock { catalog } => super::updates::lock(store, config_path, catalog, false),
    CatalogCommand::Review { catalog } => super::updates::review(store, config_path, catalog),
    CatalogCommand::Approve {
      catalog,
      files,
      version,
    } => super::updates::approve(store, config_path, catalog, &files, version.as_deref()),
    CatalogCommand::RequestOwner {
      catalog,
      out,
      new_recovery_key_out,
    } => {
      let request = Request::RequestOwner {
        catalog,
        out: Some(absolute(&out)?),
        next_recovery: NewRecovery::File(absolute(&new_recovery_key_out)?),
      };
      let Reply::Requested(key, _) = change(store, config_path, request)? else {
        return Err("the node sent no key".into());
      };
      println!("{key}");
      eprintln!(
        "send {} to the owner, and tell them this KeyID another way, such as by telephone\nonce the catalog is yours, {} is its recovery key; move it offline",
        out.display(),
        new_recovery_key_out.display()
      );
      Ok(())
    }
    CatalogCommand::Transfer {
      catalog,
      to,
      key,
      recovery_key,
    } => {
      let request = Request::TransferOwner {
        catalog,
        request: Given::File(absolute(&to)?),
        key,
        recovery: Given::File(absolute(&recovery_key)?),
      };
      change(store, config_path, request)?;
      eprintln!(
        "catalog {catalog} belongs to {key}\nyour recovery key is spent, and the new owner holds the next one; destroy every copy of yours\nto keep serving its files, follow it with space: kimquy catalog follow {catalog}"
      );
      Ok(())
    }
    CatalogCommand::Recover {
      catalog,
      recovery_key,
      new_recovery_key_out,
    } => {
      let request = Request::RecoverCatalog {
        catalog,
        recovery: Given::File(absolute(&recovery_key)?),
        next_recovery: NewRecovery::File(absolute(&new_recovery_key_out)?),
      };
      change(store, config_path, request)?;
      eprintln!(
        "catalog {catalog} has a new owner key; the old recovery key is spent, and the next one is in {}\nmove it away from this machine, then check your copy: kimquy catalog check-recovery-key {catalog} --recovery-key <file>",
        new_recovery_key_out.display()
      );
      Ok(())
    }
    CatalogCommand::List {
      directory: Some(directory),
    } => {
      let (verified, view) = catalogs
        .view::<DirectoryEntry>(&directory)
        .map_err(error)?
        .ok_or_else(|| format!("this node keeps no head of {directory}; follow it first"))?;
      if verified.header.kind != CatalogKind::Directory {
        return Err(format!("{directory} is not a directory"));
      }
      for (_, listed) in view.iter() {
        let entry = &listed.entry;
        println!(
          "{}  {}  {}",
          entry.catalog,
          entry.name,
          entry.description.as_deref().unwrap_or("")
        );
      }
      Ok(())
    }
    CatalogCommand::List { directory: None } => {
      for id in catalogs.known().map_err(error)? {
        let Some(head) = catalogs.head(&id).map_err(error)? else {
          println!(
            "{id}  (its head cannot be read; a running node that follows it fetches it again)"
          );
          continue;
        };
        let header = match head.verify() {
          Ok((verified, _)) => verified.header,
          Err(e) => {
            println!("{id}  (does not verify: {e})");
            continue;
          }
        };
        let entries = match header.kind {
          CatalogKind::Content => catalogs
            .view::<Record>(&id)
            .map(|v| v.map(|(_, v)| (v.len(), "files"))),
          CatalogKind::Directory => catalogs
            .view::<DirectoryEntry>(&id)
            .map(|v| v.map(|(_, v)| (v.len(), "catalogs"))),
          CatalogKind::Blocklist => catalogs
            .view::<BlockEntry>(&id)
            .map(|v| v.map(|(_, v)| (v.len(), "blocked"))),
        };
        match entries {
          Ok(Some((count, what))) => println!(
            "{id}  {}  (version {}, {count} {what})",
            header.name, header.seq
          ),
          Ok(None) => {}
          Err(e) => println!(
            "{id}  {}  (version {}, not synced: {e})",
            header.name, header.seq
          ),
        }
      }
      Ok(())
    }
    CatalogCommand::Status { catalog } => {
      let status = match ControlClient::connect(store).map_err(error)? {
        Some(node) => match node.send(&Request::Status { catalog }).map_err(error)? {
          Reply::Status(status) => status,
          _ => return Err("the node sent no status".into()),
        },
        None => {
          let config = load_config(config_path)?;
          let runtime = tokio::runtime::Runtime::new().map_err(|e| e.to_string())?;
          runtime.block_on(async {
            let node = Node::start(store, config).await.map_err(error)?;
            node.upkeep().await.map_err(error)?;
            let status = node.status(catalog).await;
            node.shutdown().await.map_err(error)?;
            status.map_err(error)
          })?
        }
      };
      print_status(&status);
      Ok(())
    }
    CatalogCommand::Needs => {
      let needs = match ControlClient::connect(store).map_err(error)? {
        Some(node) => match node.send(&Request::Needs).map_err(error)? {
          Reply::Needs(needs) => needs,
          _ => return Err("the node sent no list".into()),
        },
        None => {
          let config = load_config(config_path)?;
          let runtime = tokio::runtime::Runtime::new().map_err(|e| e.to_string())?;
          runtime.block_on(async {
            let node = Node::start(store, config).await.map_err(error)?;
            node.upkeep().await.map_err(error)?;
            let needs = node.needs().await;
            node.shutdown().await.map_err(error)?;
            needs.map_err(error)
          })?
        }
      };
      if needs.is_empty() {
        println!("every catalog found has as many holders as shards per group");
      }
      for need in needs {
        println!(
          "{}  {}  {} of {} holders, {} established",
          need.catalog, need.name, need.holders, need.needed, need.established
        );
      }
      Ok(())
    }
    CatalogCommand::Follow { catalog, quota } => {
      super::follow::follow(store, config_path, catalog, quota)
    }
    CatalogCommand::Files { catalog } => {
      let (_, view) = catalogs
        .view::<Record>(&catalog)
        .map_err(error)?
        .ok_or("this node knows no catalog of files with this ID")?;
      for (key, visible) in view.iter() {
        let record = &visible.entry;
        println!(
          "{}  {}  {} bytes  {}  {}",
          hex(key),
          record.path,
          record.size,
          record.license.id(),
          record.title
        );
      }
      Ok(())
    }
  }
}

fn print_recovery(recovery: &RecoveryKey) {
  match recovery.checked {
    Some(time) => println!(
      "  recovery key {}  checked {} days ago",
      recovery.id,
      now().saturating_sub(time) / 86_400
    ),
    None => println!("  recovery key {}  no copy was checked", recovery.id),
  }
  if let Some(file) = recovery.written.as_ref().filter(|_| recovery.present) {
    println!("  it is still on this machine: {}", file.display());
  }
}

fn print_status(status: &CatalogStatus) {
  let place = |l: &Location| {
    format!(
      "{} {}",
      l.country.as_deref().unwrap_or("-"),
      l.network.as_deref().unwrap_or("-")
    )
  };
  println!("holders: {}", status.holders.len());
  for h in &status.holders {
    let standing = match (h.standing, h.proven_since) {
      (HolderStanding::Proven, Some(since)) => {
        format!("proven for {} days", now().saturating_sub(since) / 86_400)
      }
      (HolderStanding::Proven, None) => "proven".to_string(),
      (HolderStanding::Unproven, _) if h.capacity == 0 => "shares what it read".to_string(),
      (HolderStanding::Unproven, _) => "not audited yet".to_string(),
      (HolderStanding::Lost, _) => "lost".to_string(),
    };
    let trusted = h.trusted_since.map_or(String::new(), |since| {
      let days = now().saturating_sub(since) / 86_400;
      format!("  {days} days by a trusted node")
    });
    println!(
      "  {}  {} bytes  counted {}  declared {}  {standing}{trusted}{}",
      hex(&h.public_key),
      h.capacity,
      place(&h.counted),
      place(&h.declared),
      if h.answered { "" } else { "  no answer" }
    );
  }
  if status.checked() < status.files {
    println!(
      "checked {} of {} files so far, a random sample; a running node checks the rest",
      status.checked(),
      status.files
    );
  }
  println!(
    "files: {}, below target: {}, layout unknown: {}",
    status.files, status.below_target, status.spread.unknown.count
  );
  for f in &status.listed {
    let needs = if f.fewest_live < f.data {
      "  needs a source"
    } else {
      ""
    };
    println!(
      "  {}  {}  {} groups below target, fewest live {} of {}{needs}",
      f.content, f.path, f.below_target, f.fewest_live, f.target
    );
  }
  let unlisted = status
    .below_target
    .saturating_sub(status.listed.len() as u64);
  if unlisted > 0 {
    println!("  and {unlisted} more");
  }
}

fn print_details(details: &CatalogDetails) {
  let header = &details.header;
  println!("name          {}", header.name);
  println!("kind          {}", header.kind.name());
  println!("contact       {}", header.contact);
  for (name, text) in [
    ("description", &header.description),
    ("homepage", &header.homepage),
  ] {
    if let Some(text) = text {
      println!("{name:<12}  {text}");
    }
  }
  if !header.languages.is_empty() {
    println!("languages     {}", header.languages.join(", "));
  }
  if let Some(coding) = header.defaults.coding {
    println!("coding        {}+{}", coding.data(), coding.parity());
  }
  match header.defaults.block_size {
    None => {}
    Some(BlockChoice::Auto) => println!("block size    auto"),
    Some(BlockChoice::Fixed(size)) => println!("block size    {size}"),
  }
  if let Some(threshold) = header.defaults.healing_threshold {
    println!("healing below {threshold} shards");
  }
  println!("version       {}", header.seq);
  println!("signers");
  for signer in &details.signers {
    let version = match signer.version {
      Some(version) => format!("version {version}"),
      None => "published nothing yet".into(),
    };
    let owner = if signer.owner { ", owner" } else { "" };
    let own = if details.own_key == Some(signer.key) {
      ", this node"
    } else {
      ""
    };
    println!(
      "  {}  {}  ({version}{owner}{own})",
      signer.key, signer.label
    );
  }
}

fn parse_coding(text: &str) -> Result<CodingParams, String> {
  let invalid = || format!("--coding {text}: expected data+parity, such as 10+30");
  let (data, parity) = text.split_once('+').ok_or_else(invalid)?;
  let count = |n: &str| n.trim().parse::<usize>().map_err(|_| invalid());
  CodingParams::new(count(data)?, count(parity)?).map_err(|e| format!("--coding {text}: {e}"))
}

fn now() -> u64 {
  std::time::SystemTime::now()
    .duration_since(std::time::UNIX_EPOCH)
    .map_or(0, |d| d.as_secs())
}
