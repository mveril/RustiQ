use serde_json::Error as SerdeError;
use std::{
    fs,
    io::{self, Read, Seek},
    path::{Path, PathBuf},
};
use tempfile::NamedTempFile;
use thiserror::Error;

#[cfg(feature = "online")]
use reqwest::{blocking::ClientBuilder as BlockingClientBuilder, ClientBuilder, Url};
#[cfg(feature = "online")]
use std::{collections::HashMap, str::FromStr};
#[cfg(feature = "online")]
use tokio::io::AsyncWriteExt;

use super::{basis_file::BasisFile, BasisId, InvalidBasisId};
#[cfg(feature = "online")]
use super::{basis_id::OwnedBasisId, metadata::BasisSetDetail};
#[cfg(feature = "online")]
use const_format::formatcp;

#[cfg(feature = "online")]
const USER_AGENT: &str = formatcp!(
    "{}/{} ({}; {}; +{})",
    "RustiQ",
    env!("CARGO_PKG_VERSION"),
    std::env::consts::OS,
    std::env::consts::ARCH,
    env!("CARGO_PKG_REPOSITORY"),
);

#[cfg(feature = "online")]
const BASE_URL: &str = "https://www.basissetexchange.org/";

/// Struct representing a storage for basis set files.
/// This structure provides functionalities to manage, retrieve, download, and remove basis set files.
pub struct BasisStore {
    path: Box<Path>,
    #[cfg(feature = "online")]
    url: Url,
}

/// A basis set installed in a [`BasisStore`].
///
/// `id` is the normalized BSE storage key and `name` is the canonical name
/// declared in the basis-set JSON file.
#[derive(Debug)]
pub struct BasisEntry {
    id: BasisId<'static>,
    basis: BasisFile,
}

impl BasisEntry {
    /// The normalized identifier used to locate this basis set in the store.
    #[allow(
        dead_code,
        reason = "Retained scientific helpers and representations support tests, benchmarks, or future internal use"
    )]
    #[must_use]
    pub fn id(&self) -> &BasisId<'static> {
        &self.id
    }

    /// The canonical basis-set name declared by BSE.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.basis.name
    }

    /// Consumes the entry and returns its decoded basis set.
    #[must_use]
    pub fn into_basis_file(self) -> BasisFile {
        self.basis
    }
}

impl BasisStore {
    /// Creates a new `BasisStore` instance.
    ///
    /// # Arguments
    /// * `path` - A reference to a path where the basis files are stored.
    ///
    /// # Panics
    ///
    /// Panics if the built-in Basis Set Exchange URL is changed to an invalid URL.
    pub fn new(path: &impl AsRef<Path>) -> BasisStore {
        BasisStore {
            path: path.as_ref().to_owned().into_boxed_path(),
            #[cfg(feature = "online")]
            url: Url::from_str(BASE_URL).expect("the built-in Basis Set Exchange URL is valid"),
        }
    }

    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Constructs the full path for a given BSE basis file name.
    ///
    /// # Arguments
    /// * `name` - The name of the basis file (without extension).
    fn get_path(&self, id: &BasisId<'_>) -> PathBuf {
        self.path.join(format!("{id}.json"))
    }

    /// Finds a stored file by its normalized BSE identifier.
    fn existing_path(&self, name: &str) -> io::Result<Option<PathBuf>> {
        let id = BasisId::new(name).map_err(io::Error::from)?;
        let path = self.get_path(&id);
        Ok(path.exists().then_some(path))
    }

    /// Retrieves a `BasisFile` by its name from the store.
    ///
    /// # Arguments
    /// * `name` - The name of the basis file (without extension).
    ///
    /// # Errors
    /// Returns a [`FileError::Io`] if the file cannot be opened, or
    /// [`FileError::Serde`] if it cannot be deserialized from JSON.
    pub fn get(&self, name: &str) -> Result<Option<BasisFile>, FileError> {
        let Some(basis_path) = self.existing_path(name)? else {
            return Ok(None);
        };
        let file = fs::File::open(&basis_path)?;
        let basis_file = BasisFile::from_reader(file)?;
        Ok(Some(basis_file))
    }

    /// Retrieves a `BasisFile` by its name from the store.
    ///
    /// # Arguments
    /// * `name` - The name of the basis file (without extension).
    ///
    /// # Errors
    /// Returns a [`FileError::Io`] if the file cannot be opened, or
    /// [`FileError::Serde`] if it cannot be deserialized from JSON.
    #[cfg(feature = "online")]
    pub fn get_or_download(&self, name: &str) -> Result<BasisFile, DownloadParseSaveError> {
        if let Some(data) = self.get(name)? {
            return Ok(data);
        }
        self.download_sync(name)?;
        self.get(name)?
            .ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::NotFound,
                    format!("basis file '{name}' was not created after download"),
                )
            })
            .map_err(Into::into)
    }

    /// Copies a basis file from another store into this store.
    #[cfg(any(test, feature = "bench"))]
    #[allow(
        dead_code,
        reason = "Retained scientific helpers and representations support tests, benchmarks, or future internal use"
    )]
    ///
    /// # Errors
    ///
    /// Returns an error for an invalid basis identifier or if creating directories or copying the file fails.
    pub fn copy_from(&self, source: &BasisStore, name: &str) -> io::Result<()> {
        let id = BasisId::new(name)?;
        let destination = self.get_path(&id);
        if let Some(parent) = destination.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::copy(source.get_path(&id), destination)?;
        Ok(())
    }

    /// Returns the package-local fixture basis store used by tests and benches.
    #[cfg(any(test, feature = "bench"))]
    #[allow(
        dead_code,
        reason = "Retained scientific helpers and representations support tests, benchmarks, or future internal use"
    )]
    #[must_use]
    pub fn repository_fixtures() -> BasisStore {
        BasisStore::new(&PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/data"))
    }

    /// Lists all installed basis sets.
    ///
    /// # Errors
    /// Returns an [`io::Result`] if the directory cannot be read. Individual
    /// basis files may yield [`FileError`] while they are decoded.
    pub fn list(&self) -> io::Result<impl Iterator<Item = Result<BasisEntry, FileError>>> {
        let read_dir = if self.path.exists() {
            Some(self.path.read_dir()?)
        } else {
            None
        }
        .into_iter()
        .flatten();

        let result = read_dir.filter_map(|entry_result| match entry_result {
            Ok(entry) => {
                let path = entry.path();
                if !path.is_file() || path.extension().unwrap_or_default().to_str() != Some("json")
                {
                    return None;
                }

                (|| {
                    let stem = path
                        .file_stem()
                        .and_then(|stem| stem.to_str())
                        .ok_or_else(|| io::Error::other("invalid basis file name"))?;
                    let id = BasisId::new(stem)
                        .map(BasisId::into_owned)
                        .map_err(io::Error::from)?;
                    if id.as_str() != stem {
                        return Ok(None);
                    }
                    let basis = BasisFile::from_reader(fs::File::open(path)?)?;
                    Ok(Some(BasisEntry { id, basis }))
                })()
                .transpose()
            }
            Err(err) => Some(Err(err.into())),
        });

        Ok(result)
    }

    /// Lists all basis set metadata available online (synchronous).
    ///
    /// # Errors
    /// Returns a [`DownloadParseError::Http`] if the HTTP request fails,
    /// or [`DownloadParseError::Serde`] if the JSON response cannot be parsed.
    #[cfg(feature = "online")]
    pub fn list_online_sync(
        &self,
    ) -> Result<HashMap<BasisId<'static>, BasisSetDetail>, DownloadParseError> {
        let url = format!("{}{}", self.url, "api/metadata");
        let client = BlockingClientBuilder::new()
            .user_agent(USER_AGENT)
            .build()?;
        let basis_sets: HashMap<OwnedBasisId, BasisSetDetail> =
            client.get(url).send()?.error_for_status()?.json()?;
        Ok(basis_sets
            .into_iter()
            .map(|(id, detail)| (id.0, detail))
            .collect())
    }

    /// Lists all basis set metadata available online (asynchronous).
    ///
    /// # Errors
    /// Returns a [`DownloadParseError::Http`] if the HTTP request fails,
    /// or [`DownloadParseError::Serde`] if the JSON response cannot be parsed.
    #[cfg(feature = "online")]
    #[allow(
        dead_code,
        reason = "Retained scientific helpers and representations support tests, benchmarks, or future internal use"
    )]
    pub async fn list_online(
        &self,
    ) -> Result<HashMap<BasisId<'static>, BasisSetDetail>, DownloadParseError> {
        let url = format!("{}{}", self.url, "api/metadata");
        let client = ClientBuilder::new().user_agent(USER_AGENT).build()?;
        let basis_sets: HashMap<OwnedBasisId, BasisSetDetail> = client
            .get(url)
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?;
        Ok(basis_sets
            .into_iter()
            .map(|(id, detail)| (id.0, detail))
            .collect())
    }

    /// Downloads a basis set file asynchronously from a remote URL and saves it locally.
    /// Reports download progress through a `progress_callback` function.
    ///
    /// # Arguments
    /// * `name` - The name of the basis set to download.
    /// * `progress_callback` - A mutable reference to a function that receives progress updates (bytes downloaded, optional total size).
    ///
    /// # Errors
    /// This function returns a [`DownloadSaveError::Http`] if the HTTP request fails,
    /// or a [`DownloadSaveError::Save`] if the file cannot be saved.
    #[cfg(feature = "online")]
    fn basis_url(&self, name: &str) -> io::Result<Url> {
        BasisId::new(name).map_err(io::Error::from)?;
        let mut url = self.url.clone();
        url.path_segments_mut()
            .map_err(|()| io::Error::new(io::ErrorKind::InvalidInput, "invalid BSE base URL"))?
            .extend(["api", "basis", name, "format", "json"]);
        Ok(url)
    }

    #[cfg(feature = "online")]
    ///
    /// # Errors
    ///
    /// Returns an error for an invalid identifier, an unsuccessful HTTP request, or a filesystem failure.
    pub async fn download(
        &self,
        name: &str,
        progress_callback: &mut impl FnMut(u64, Option<u64>),
    ) -> Result<(), DownloadSaveError> {
        let url = self.basis_url(name).map_err(SaveError::from)?;
        // Start downloading the file
        let client = ClientBuilder::new().user_agent(USER_AGENT).build()?;
        let mut response = client.get(url).send().await?.error_for_status()?;
        let total_size = response.content_length();
        let id = BasisId::new(name)
            .map_err(io::Error::from)
            .map_err(SaveError::from)?;
        let path = self.get_path(&id);
        let parent = path
            .parent()
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "invalid file path"))
            .map_err(SaveError::from)?;
        tokio::fs::create_dir_all(parent)
            .await
            .map_err(SaveError::from)?;
        let temp_file = NamedTempFile::new_in(parent).map_err(SaveError::from)?;
        let (file, temp_path) = temp_file.into_parts();
        let mut file = tokio::fs::File::from_std(file);
        let mut downloaded: u64 = 0;
        while let Some(chunk) = response.chunk().await? {
            file.write_all(&chunk).await.map_err(SaveError::from)?;
            downloaded += chunk.len() as u64;

            // Update the progress
            progress_callback(downloaded, total_size);
        }
        file.flush().await.map_err(SaveError::from)?;
        file.sync_all().await.map_err(SaveError::from)?;
        let file = file.into_std().await;
        NamedTempFile::from_parts(file, temp_path)
            .persist(path)
            .map_err(SaveError::from)?;
        Ok(())
    }

    /// Downloads a basis set file synchronously from a remote URL and saves it locally.
    ///
    /// # Arguments
    /// * `name` - The name of the basis set to download.
    /// * `progress_callback` - A mutable reference to a function that receives progress updates (bytes downloaded, optional total size).
    ///
    /// # Errors
    /// This function returns a [`DownloadSaveError::Http`] if the HTTP request fails,
    /// or a [`DownloadSaveError::Save`] if the file cannot be saved.
    #[cfg(feature = "online")]
    #[allow(
        dead_code,
        reason = "Retained scientific helpers and representations support tests, benchmarks, or future internal use"
    )]
    pub fn download_sync(&self, name: &str) -> Result<(), DownloadSaveError> {
        let url = self.basis_url(name).map_err(SaveError::from)?;
        // Start downloading the file
        let client = BlockingClientBuilder::new()
            .user_agent(USER_AGENT)
            .build()?;
        let mut response = client.get(url).send()?.error_for_status()?;
        self.save(name, &mut response)?;
        Ok(())
    }

    /// Import a basis set file synchronously from a reader and saves it locally.
    ///
    /// # Arguments
    /// * data - The content of the basis set file to save.
    ///
    /// # Errors
    /// This function returns an [`ImportError::Serde`] if the file cannot be parsed as a
    /// [`BasisFile`], or an [`ImportError::Save`] if it cannot be saved.
    pub fn import<R: Read + Seek>(&self, mut data: R) -> Result<String, ImportError> {
        let basis = BasisFile::from_reader(&mut data)?;
        let id = basis.id()?;
        self.import_as_raw(id.as_str(), data)?;
        Ok(basis.name)
    }

    fn import_as_raw<R: Read + Seek>(&self, name: &str, mut data: R) -> Result<(), SaveError> {
        data.seek(io::SeekFrom::Start(0))?;
        self.save(name, &mut data)?;
        Ok(())
    }

    fn save<R: Read>(&self, name: &str, data: &mut R) -> Result<(), SaveError> {
        let id = BasisId::new(name).map_err(io::Error::from)?;
        let path = self.get_path(&id);
        let parent = path
            .parent()
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "invalid file path"))?;
        fs::create_dir_all(parent)?;

        let mut temp_file = NamedTempFile::new_in(parent)?;
        io::copy(data, &mut temp_file)?;
        temp_file.as_file().sync_all()?;
        temp_file.persist(path)?;
        Ok(())
    }

    /// Removes specific basis files from the store.
    ///
    /// This function accepts any type that can be converted into an iterator of strings (such as a vector of strings or an array of string slices).
    ///
    /// # Arguments
    /// * `names` - An iterator over the names of the basis files to remove (without extensions).
    ///
    /// Missing files are ignored so repeated removals are idempotent.
    ///
    /// # Errors
    /// This function returns an [`io::Result<()>`]. If any file cannot be removed for a reason other than not existing, the function will return an [`io::Error`].
    /// It stops at the first error encountered and doesn't attempt to remove further files.
    ///
    /// # Examples
    /// ```rust
    /// # use rustiq_core::basis::BasisStore;
    /// # let directory = tempfile::tempdir().expect("temporary basis directory");
    /// # let store = BasisStore::new(&directory);
    /// let names = vec!["basis1", "basis2", "basis3"];
    /// store.remove(names).expect("Failed to remove files");
    /// ```
    pub fn remove<I>(&self, names: I) -> io::Result<()>
    where
        I: IntoIterator,
        I::Item: AsRef<str>,
    {
        for name in names {
            let Some(path) = self.existing_path(name.as_ref())? else {
                continue;
            };
            match fs::remove_file(path) {
                Ok(()) => {}
                Err(err) if err.kind() == io::ErrorKind::NotFound => {}
                Err(err) => return Err(err),
            }
        }
        Ok(())
    }

    /// Removes all files and directories within the basis store.
    ///
    /// # Errors
    /// Returns a [`io::Error`] if the directory cannot be removed.
    pub fn remove_all(&self) -> io::Result<()> {
        if self.path.exists() {
            fs::remove_dir_all(&self.path)?;
        }
        Ok(())
    }
}

/// Custom error type for file-related operations in `BasisStore`.
#[derive(Error, Debug)]
#[non_exhaustive]
pub enum FileError {
    /// I/O error occurred.
    #[error("I/O error: {0}")]
    Io(#[from] io::Error),

    /// Serde JSON deserialization error.
    #[error("Serialization error: {0}")]
    Serde(#[from] SerdeError),
}

#[cfg(feature = "online")]
impl From<FileError> for DownloadParseSaveError {
    fn from(value: FileError) -> Self {
        match value {
            FileError::Io(error) => Self::Io(error),
            FileError::Serde(error) => Self::Serde(error),
        }
    }
}

/// Error type for importing a basis file into the store.
#[derive(Error, Debug)]
#[non_exhaustive]
pub enum ImportError {
    /// The imported JSON could not be deserialized.
    #[error("Serialization error: {0}")]
    Serde(#[from] SerdeError),
    /// The basis-set name cannot be used as a safe local identifier.
    #[error(transparent)]
    InvalidBasisId(#[from] InvalidBasisId),

    /// The validated basis file could not be saved.
    #[error(transparent)]
    Save(#[from] SaveError),
}

/// Error type for atomic basis file writes.
#[derive(Error, Debug)]
#[non_exhaustive]
pub enum SaveError {
    /// I/O error occurred while writing the temporary file.
    #[error("I/O error while saving: {0}")]
    Io(#[from] io::Error),

    /// The completed temporary file could not replace the destination.
    #[error("failed to persist temporary file: {0}")]
    Persist(#[from] tempfile::PersistError),
}

/// Custom error type for errors occurring during the online listing of basis sets.
#[cfg(feature = "online")]
#[derive(Error, Debug)]
#[non_exhaustive]
pub enum DownloadParseError {
    /// HTTP error occurred during the download.
    #[error("HTTP error: {0}")]
    Http(#[from] reqwest::Error),

    /// Serde JSON deserialization error.
    #[error("Serialization error: {0}")]
    Serde(#[from] SerdeError),
}

/// Custom error type for downloading and saving basis set files in `BasisStore`.
#[cfg(feature = "online")]
#[derive(Error, Debug)]
#[non_exhaustive]
pub enum DownloadSaveError {
    /// Error occurred while saving the downloaded file.
    #[error(transparent)]
    Save(#[from] SaveError),

    /// HTTP error occurred during the download.
    #[error("HTTP error: {0}")]
    Http(#[from] reqwest::Error),
}

/// Custom error type for downloading and saving basis set files in `BasisStore`.
#[cfg(feature = "online")]
#[derive(Error, Debug)]
#[non_exhaustive]
pub enum DownloadParseSaveError {
    /// I/O error occurred while reading a saved basis file.
    #[error("I/O error: {0}")]
    Io(#[from] io::Error),

    /// Error occurred while saving the downloaded file.
    #[error(transparent)]
    Save(#[from] SaveError),

    /// Serde JSON deserialization error.
    #[error("Serialization error: {0}")]
    Serde(#[from] SerdeError),

    /// HTTP error occurred during the download.
    #[error("HTTP error: {0}")]
    Http(#[from] reqwest::Error),
}
#[cfg(feature = "online")]
impl From<DownloadParseError> for DownloadParseSaveError {
    fn from(err: DownloadParseError) -> Self {
        match err {
            DownloadParseError::Http(e) => DownloadParseSaveError::Http(e),
            DownloadParseError::Serde(e) => DownloadParseSaveError::Serde(e),
        }
    }
}

#[cfg(feature = "online")]
impl From<DownloadSaveError> for DownloadParseSaveError {
    fn from(value: DownloadSaveError) -> Self {
        match value {
            DownloadSaveError::Http(e) => DownloadParseSaveError::Http(e),
            DownloadSaveError::Save(e) => DownloadParseSaveError::Save(e),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    struct FailingReader(bool);

    impl Read for FailingReader {
        fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
            if self.0 {
                return Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "simulated read error",
                ));
            }

            self.0 = true;
            let partial_data = b"partial";
            buffer[..partial_data.len()].copy_from_slice(partial_data);
            Ok(partial_data.len())
        }
    }

    #[cfg_attr(
        target_family = "wasm",
        ignore = "Requires native filesystem basis storage (#334)"
    )]
    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn test_get_returns_none_for_missing_basis_file() {
        let temp_dir = tempfile::tempdir().unwrap();
        let store = BasisStore::new(&temp_dir);

        let basis = store.get("missing").unwrap();

        assert!(basis.is_none());
    }

    #[cfg_attr(
        target_family = "wasm",
        ignore = "Requires native filesystem basis storage (#334)"
    )]
    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn test_rejects_invalid_basis_names() {
        let directory = tempfile::tempdir().unwrap();
        let store = BasisStore::new(&directory);

        for name in ["", ".", "..", "..\\escape", "C:\\escape"] {
            let error = store.get(name).unwrap_err();
            assert!(matches!(
                error,
                FileError::Io(ref error) if error.kind() == io::ErrorKind::InvalidInput
            ));
            assert_eq!(
                store.remove([name]).unwrap_err().kind(),
                io::ErrorKind::InvalidInput
            );
        }
    }

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn test_storage_id_matches_bse_name_transformation() {
        assert_eq!(BasisId::new("6-31G*").unwrap().as_str(), "6-31g_st_");
        assert_eq!(BasisId::new("cc-pV/DZ").unwrap().as_str(), "cc-pv_sl_dz");
    }

    #[cfg_attr(
        target_family = "wasm",
        ignore = "Requires native filesystem basis storage (#334)"
    )]
    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn test_get_uses_bse_storage_id() {
        let temp_dir = tempfile::tempdir().unwrap();
        let store = BasisStore::new(&temp_dir);
        let fixture = fs::File::open(
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/data/sto-3g.json"),
        )
        .unwrap();

        store
            .save("6-31G*", &mut io::BufReader::new(fixture))
            .unwrap();

        assert!(temp_dir.path().join("6-31g_st_.json").exists());
        assert!(store.get("6-31g*").unwrap().is_some());
    }

    #[cfg_attr(
        target_family = "wasm",
        ignore = "Requires native filesystem basis storage (#334)"
    )]
    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn test_list_returns_basis_entries_instead_of_directory_entries() {
        let temp_dir = tempfile::tempdir().unwrap();
        let store = BasisStore::new(&temp_dir);
        let fixture = fs::File::open(
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/data/sto-3g.json"),
        )
        .unwrap();
        store
            .save("6-31G*", &mut io::BufReader::new(fixture))
            .unwrap();

        let entries: Vec<_> = store.list().unwrap().collect::<Result<_, _>>().unwrap();

        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].id().as_str(), "6-31g_st_");
        assert_eq!(entries[0].name(), "STO-3G");
    }

    #[cfg_attr(
        target_family = "wasm",
        ignore = "Requires native filesystem basis storage (#334)"
    )]
    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn test_save_keeps_existing_file_when_reading_fails() {
        let temp_dir = tempfile::tempdir().unwrap();
        let store = BasisStore::new(&temp_dir.path());
        let destination = temp_dir.path().join("test.json");
        fs::write(&destination, b"existing data").unwrap();

        let error = store.save("test", &mut FailingReader(false)).unwrap_err();

        assert!(matches!(
            error,
            SaveError::Io(ref error) if error.kind() == io::ErrorKind::UnexpectedEof
        ));
        assert_eq!(fs::read(&destination).unwrap(), b"existing data");
        assert_eq!(fs::read_dir(temp_dir.path()).unwrap().count(), 1);
    }

    #[cfg_attr(
        target_family = "wasm",
        ignore = "Requires native filesystem basis storage (#334)"
    )]
    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn test_import_rejects_an_invalid_basis_name() {
        let temp_dir = tempfile::tempdir().unwrap();
        let store = BasisStore::new(&temp_dir);
        let fixture = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/data/sto-3g.json");
        let mut basis: serde_json::Value =
            serde_json::from_slice(&fs::read(fixture).unwrap()).unwrap();
        basis["name"] = serde_json::Value::String("..".to_owned());

        let error = store
            .import(io::Cursor::new(serde_json::to_vec(&basis).unwrap()))
            .unwrap_err();

        assert!(matches!(error, ImportError::InvalidBasisId(_)));
        assert_eq!(fs::read_dir(temp_dir.path()).unwrap().count(), 0);
    }
}
