//! Publisher parameters signed into a catalog: defaults in the header and
//! replication overrides in a record.
//!
//! Keys are the option names of the configuration (`docs/configuration.md`,
//! "Publisher parameters"), so a value reads the same in a config file, a sidecar
//! and a catalog.

use ciborium::Value;
use kimquy_content::BlockSize;
use kimquy_content::cbor::{Fields, MapBuilder};
use kimquy_erasure::CodingParams;

use crate::{CatalogError, ensure};

/// Codec choice of `compression.codec`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompressionCodec {
  /// Compress when it saves at least `compression.min_saving`.
  Auto,
  /// Store files as they are.
  None,
  /// Always compress.
  Zstd,
}

impl CompressionCodec {
  fn name(self) -> &'static str {
    match self {
      Self::Auto => "auto",
      Self::None => "none",
      Self::Zstd => "zstd",
    }
  }
}

/// Choice of `coding.block_size`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlockChoice {
  /// By the length of each file; see [`kimquy_erasure::auto_block_size`].
  Auto,
  /// The same for every file.
  Fixed(BlockSize),
}

/// Publisher parameters. A parameter left `None` takes the value of the next
/// wider scope, or its built-in default.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PublisherParams {
  /// `coding.data` and `coding.parity`.
  pub coding: Option<CodingParams>,
  /// `coding.block_size`: bytes of a full shard.
  pub block_size: Option<BlockChoice>,
  /// `healing.threshold`: shards per group below which holders rebuild.
  pub healing_threshold: Option<u16>,
  /// `placement.max_share_per_country`, in percent.
  pub max_share_per_country: Option<u8>,
  /// `placement.max_share_per_network`, in percent.
  pub max_share_per_network: Option<u8>,
  /// `audits.per_holder_per_day`.
  pub audits_per_holder_per_day: Option<u32>,
  /// `compression.codec`.
  pub compression_codec: Option<CompressionCodec>,
  /// `compression.level`.
  pub compression_level: Option<i32>,
  /// `compression.min_saving`, in percent.
  pub compression_min_saving: Option<u8>,
  /// `bittorrent.create_torrent`.
  pub create_torrent: Option<bool>,
}

impl PublisherParams {
  /// These parameters, with each one they leave unset taken from `base`, as
  /// a file's parameters lie over its folder's and the catalog's.
  pub fn over(&self, base: &Self) -> Self {
    Self {
      coding: self.coding.or(base.coding),
      block_size: self.block_size.or(base.block_size),
      healing_threshold: self.healing_threshold.or(base.healing_threshold),
      max_share_per_country: self.max_share_per_country.or(base.max_share_per_country),
      max_share_per_network: self.max_share_per_network.or(base.max_share_per_network),
      audits_per_holder_per_day: self
        .audits_per_holder_per_day
        .or(base.audits_per_holder_per_day),
      compression_codec: self.compression_codec.or(base.compression_codec),
      compression_level: self.compression_level.or(base.compression_level),
      compression_min_saving: self.compression_min_saving.or(base.compression_min_saving),
      create_torrent: self.create_torrent.or(base.create_torrent),
    }
  }

  /// Whether no parameter is set.
  pub fn is_empty(&self) -> bool {
    *self == Self::default()
  }

  /// Whether only replication parameters are set, the ones a record may
  /// override; the others change the stored bytes and live in the layout record.
  pub fn is_replication_only(&self) -> bool {
    self.coding.is_none()
      && self.block_size.is_none()
      && self.compression_codec.is_none()
      && self.compression_level.is_none()
      && self.compression_min_saving.is_none()
      && self.create_torrent.is_none()
  }

  /// Encodes the parameters that are set, keyed by option name.
  pub fn encode(&self) -> Result<Value, CatalogError> {
    self.check()?;
    let uint = |v: Option<u64>| v.map(|v| Value::Integer(v.into()));
    Ok(
      MapBuilder::new()
        .opt("coding.data", uint(self.coding.map(|c| c.data() as u64)))
        .opt(
          "coding.parity",
          uint(self.coding.map(|c| c.parity() as u64)),
        )
        .opt(
          "coding.block_size",
          self.block_size.map(|choice| match choice {
            BlockChoice::Auto => Value::Text("auto".into()),
            BlockChoice::Fixed(size) => Value::Integer((size.bytes() as u64).into()),
          }),
        )
        .opt(
          "healing.threshold",
          uint(self.healing_threshold.map(u64::from)),
        )
        .opt(
          "placement.max_share_per_country",
          uint(self.max_share_per_country.map(u64::from)),
        )
        .opt(
          "placement.max_share_per_network",
          uint(self.max_share_per_network.map(u64::from)),
        )
        .opt(
          "audits.per_holder_per_day",
          uint(self.audits_per_holder_per_day.map(u64::from)),
        )
        .opt(
          "compression.codec",
          self.compression_codec.map(|c| Value::Text(c.name().into())),
        )
        .opt(
          "compression.level",
          self.compression_level.map(|l| Value::Integer(l.into())),
        )
        .opt(
          "compression.min_saving",
          uint(self.compression_min_saving.map(u64::from)),
        )
        .opt(
          "bittorrent.create_torrent",
          self.create_torrent.map(Value::Bool),
        )
        .build(),
    )
  }

  /// Decodes and checks parameters.
  pub fn decode(value: Value) -> Result<Self, CatalogError> {
    let mut fields = Fields::new(value)?;
    let data = fields.uint_opt("coding.data")?;
    let parity = fields.uint_opt("coding.parity")?;
    let coding = match (data, parity) {
      (None, None) => None,
      (Some(d), Some(p)) => Some(
        CodingParams::new(narrow(d, "coding.data")?, narrow(p, "coding.parity")?)
          .map_err(|e| CatalogError::Invalid(e.to_string()))?,
      ),
      _ => {
        return Err(CatalogError::Invalid(
          "coding.data and coding.parity are set together".into(),
        ));
      }
    };
    let block_size = match fields.take_opt("coding.block_size") {
      None => None,
      Some(Value::Text(auto)) if auto == "auto" => Some(BlockChoice::Auto),
      Some(value) => {
        let bytes = value.as_integer().and_then(|n| u64::try_from(n).ok());
        let size = bytes.and_then(BlockSize::new).ok_or_else(|| {
          CatalogError::Invalid(
            "coding.block_size must be \"auto\" or a power of two from 1 to 16 MiB".into(),
          )
        })?;
        Some(BlockChoice::Fixed(size))
      }
    };
    let params = Self {
      coding,
      block_size,
      healing_threshold: narrow_opt(fields.uint_opt("healing.threshold")?, "healing.threshold")?,
      max_share_per_country: narrow_opt(
        fields.uint_opt("placement.max_share_per_country")?,
        "placement.max_share_per_country",
      )?,
      max_share_per_network: narrow_opt(
        fields.uint_opt("placement.max_share_per_network")?,
        "placement.max_share_per_network",
      )?,
      audits_per_holder_per_day: narrow_opt(
        fields.uint_opt("audits.per_holder_per_day")?,
        "audits.per_holder_per_day",
      )?,
      compression_codec: match fields.text_opt("compression.codec")?.as_deref() {
        None => None,
        Some("auto") => Some(CompressionCodec::Auto),
        Some("none") => Some(CompressionCodec::None),
        Some("zstd") => Some(CompressionCodec::Zstd),
        Some(other) => {
          return Err(CatalogError::Invalid(format!(
            "unknown compression codec {other}"
          )));
        }
      },
      compression_level: fields
        .take_opt("compression.level")
        .map(|v| match v {
          Value::Integer(i) => i32::try_from(i).map_err(|e| CatalogError::Invalid(e.to_string())),
          _ => Err(CatalogError::Invalid(
            "compression.level must be an integer".into(),
          )),
        })
        .transpose()?,
      compression_min_saving: narrow_opt(
        fields.uint_opt("compression.min_saving")?,
        "compression.min_saving",
      )?,
      create_torrent: fields.bool_opt("bittorrent.create_torrent")?,
    };
    // Parameters bind every holder, so a key this version does not know is refused.
    let extensions = fields.finish()?;
    ensure(extensions.is_empty(), || {
      "publisher parameters take no extension keys".into()
    })?;
    params.check()?;
    Ok(params)
  }

  /// Rejects values that break a guarantee, such as a healing threshold
  /// below the data shard count.
  fn check(&self) -> Result<(), CatalogError> {
    let percent = |v: Option<u8>, what: &str| {
      ensure(v.is_none_or(|p| (1..=100).contains(&p)), || {
        format!("{what} must be 1 to 100 percent")
      })
    };
    percent(
      self.max_share_per_country,
      "placement.max_share_per_country",
    )?;
    percent(
      self.max_share_per_network,
      "placement.max_share_per_network",
    )?;
    ensure(self.compression_min_saving.is_none_or(|p| p <= 100), || {
      "compression.min_saving must be at most 100 percent".into()
    })?;
    match (self.coding, self.healing_threshold) {
      (Some(coding), Some(threshold)) => check_threshold(coding, threshold),
      // A record's threshold is read against its file's layout record.
      (None, Some(threshold)) => ensure(threshold >= 2, || {
        "healing.threshold must be above the data shard count".into()
      }),
      _ => Ok(()),
    }
  }

  /// Checks parameters that stand on their own, as a header's do: without
  /// coding parameters, the built-in ones apply.
  pub(crate) fn check_standalone(&self) -> Result<(), CatalogError> {
    self.healing_threshold.map_or(Ok(()), |threshold| {
      check_threshold(self.coding.unwrap_or(CodingParams::DEFAULT), threshold)
    })
  }
}

fn check_threshold(coding: CodingParams, threshold: u16) -> Result<(), CatalogError> {
  coding
    .check_heal_threshold(usize::from(threshold))
    .map_err(|e| CatalogError::Invalid(e.to_string()))
}

fn narrow<T: TryFrom<u64>>(value: u64, what: &str) -> Result<T, CatalogError> {
  value
    .try_into()
    .map_err(|_| CatalogError::Invalid(format!("{what} is too large")))
}

fn narrow_opt<T: TryFrom<u64>>(value: Option<u64>, what: &str) -> Result<Option<T>, CatalogError> {
  value.map(|v| narrow(v, what)).transpose()
}
