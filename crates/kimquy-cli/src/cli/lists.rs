//! The `signer`, `directory` and `blocklist` commands: who publishes in a
//! catalog, and what the catalogs that list no files hold.

use std::path::Path;

use kimquy_catalog::RemovalReason;
use kimquy_content::ContentId;
use kimquy_node::{ListingInfo, Reply, Request};

use super::args::{BlocklistCommand, DirectoryCommand, SignerCommand};
use super::change;

fn content(text: &str) -> Result<ContentId, String> {
  text
    .parse()
    .map_err(|_| format!("{text} is not a ContentID of 64 hexadecimal digits"))
}

pub fn signer(store: &Path, config: &Path, command: SignerCommand) -> Result<(), String> {
  match command {
    SignerCommand::Key { catalog } => {
      let Reply::Key(key) = change(store, config, Request::SignerKey { catalog })? else {
        return Err("the node sent no key".into());
      };
      println!("{key}");
      Ok(())
    }
    SignerCommand::Add {
      catalog,
      key,
      label,
    } => {
      let request = Request::AddSigner {
        catalog,
        key,
        label: label.clone(),
      };
      change(store, config, request)?;
      eprintln!("{label} may publish in catalog {catalog} once its node hears of it");
      Ok(())
    }
    SignerCommand::Revoke {
      catalog,
      key,
      discard,
    } => {
      let request = Request::RevokeSigner {
        catalog,
        key,
        discard,
      };
      change(store, config, request)?;
      eprintln!("{key} may no longer publish in catalog {catalog}");
      Ok(())
    }
  }
}

pub fn directory(store: &Path, config: &Path, command: DirectoryCommand) -> Result<(), String> {
  let request = match command {
    DirectoryCommand::Add {
      directory,
      catalog,
      name,
      description,
    } => Request::ListCatalog {
      directory,
      catalog,
      info: ListingInfo { name, description },
    },
    DirectoryCommand::Remove { directory, catalog } => {
      Request::UnlistCatalog { directory, catalog }
    }
  };
  change(store, config, request).map(|_| ())
}

pub fn blocklist(store: &Path, config: &Path, command: BlocklistCommand) -> Result<(), String> {
  let request = match command {
    BlocklistCommand::Add {
      blocklist,
      content_id,
      reason,
      note,
    } => Request::Block {
      blocklist,
      content: content(&content_id)?,
      reason: RemovalReason::from_name(&reason).map_err(|e| e.to_string())?,
      note,
    },
    BlocklistCommand::Remove {
      blocklist,
      content_id,
    } => Request::Unblock {
      blocklist,
      content: content(&content_id)?,
    },
  };
  change(store, config, request).map(|_| ())
}
