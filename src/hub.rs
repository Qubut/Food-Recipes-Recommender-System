//! Keeps the dataset and the trained model on Hugging Face, so that a clone of the code stays small
//! and nobody has to train before using the app.

use std::io;
use std::path::{Path, PathBuf};

use hf_hub::repository::CommitOperation;
use hf_hub::{HFClientSync, HFError, RepoTypeAny};
use serde::Deserialize;
use snafu::{ResultExt, Snafu};

use crate::settings::Settings;

/// Why a file did not get from or to Hugging Face.
#[derive(Debug, Snafu)]
pub enum HubError {
    #[snafu(display("Hugging Face cannot be used"))]
    Client { source: HFError },
    #[snafu(display("cannot download {}", path.display()))]
    Download { path: PathBuf, source: HFError },
    #[snafu(display("cannot store {}", path.display()))]
    Store { path: PathBuf, source: io::Error },
    #[snafu(display(
        "cannot upload to {repository}; uploading takes an access token of its owner"
    ))]
    Upload { repository: String, source: HFError },
}

/// The repositories on Hugging Face.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HubConfig {
    /// The dataset on this computer.
    pub database: PathBuf,
    pub dataset: Repository,
    pub model: Repository,
}

/// One repository, in the version that belongs to this code. A model fits only the dataset it was
/// trained on, so both stay at a fixed version until somebody uploads anew.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Repository {
    /// Owner and name.
    pub id: String,
    pub revision: String,
    /// The page that describes it.
    pub card: PathBuf,
}

/// Each repository with the files it holds, by their place on this computer.
fn repositories(settings: &Settings) -> [(RepoTypeAny, &Repository, Vec<&Path>); 2] {
    let (hub, model) = (&settings.hub, &settings.model);
    [
        (RepoTypeAny::Dataset, &hub.dataset, vec![&hub.database]),
        (
            RepoTypeAny::Model,
            &hub.model,
            vec![&model.weights, &model.tuned],
        ),
    ]
}

/// The name of a file in its repository.
fn name(path: &Path) -> String {
    let name = path.file_name().unwrap_or_default();
    name.to_string_lossy().into_owned()
}

/// Fetches every file that is missing here. A file that exists is kept, because it may be a model
/// somebody trained.
pub fn download(settings: &Settings) -> Result<(), HubError> {
    let client = HFClientSync::new().context(ClientSnafu)?;
    let fetch = |kind, repository: &Repository, path: &Path| {
        if path.exists() {
            println!("{} is already here", path.display());
            return Ok(());
        }
        println!("downloading {}", path.display());
        // Only a complete download takes the place of the file.
        let partial = path.with_extension("partial");
        let (owner, id) = hf_hub::split_id(&repository.id);
        let fetched = client
            .repository(kind, owner, id)
            .download_file()
            .filename(name(path))
            .revision(repository.revision.as_str())
            .local_dir(partial.as_path())
            .send()
            .context(DownloadSnafu { path })?;
        std::fs::rename(fetched, path)
            .and_then(|()| std::fs::remove_dir_all(&partial))
            .context(StoreSnafu { path })
    };
    repositories(settings)
        .into_iter()
        .flat_map(|(kind, repository, files)| {
            files.into_iter().map(move |path| (kind, repository, path))
        })
        .try_for_each(|(kind, repository, path)| fetch(kind, repository, path))
}

/// Publishes the files with their descriptions, and prints the version of each repository for the
/// settings.
pub fn upload(settings: &Settings) -> Result<(), HubError> {
    let client = HFClientSync::new().context(ClientSnafu)?;
    let publish = |(kind, repository, files): (RepoTypeAny, &Repository, Vec<&Path>)| {
        let (owner, id) = hf_hub::split_id(&repository.id);
        let files = files.into_iter().map(|path| (name(path), path));
        let card = ("README.md".to_owned(), repository.card.as_path());
        let operations = files
            .chain([card])
            .map(|(name, path)| CommitOperation::add_file(name, path));
        let commit = client
            .create_repository()
            .repo_id(&repository.id)
            .repo_type(kind)
            .exist_ok(true)
            .send()
            .and_then(|_| {
                client
                    .repository(kind, owner, id)
                    .create_commit()
                    .operations(operations.collect())
                    .commit_message("Update the files the app uses")
                    .send()
            })
            .context(UploadSnafu {
                repository: &repository.id,
            })?;
        println!(
            "{} revision = {:?}",
            repository.id,
            commit.commit_oid.unwrap_or_default()
        );
        Ok(())
    };
    repositories(settings).into_iter().try_for_each(publish)
}
