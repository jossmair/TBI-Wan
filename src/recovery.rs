use crate::{TAB_LIMIT, document::{Document, Item}};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::{Arc, mpsc::{self, Receiver, SyncSender}},
    thread::{self, JoinHandle},
};
use zip::{CompressionMethod, ZipArchive, ZipWriter, write::SimpleFileOptions};

#[derive(Serialize, Deserialize)]
pub struct Course {
    pub document: Document,
    pub page: usize,
    pub revision: u64,
    pub saved_revision: Option<u64>,
    pub filename: Option<PathBuf>,
    pub source_revision: Option<u64>,
    #[serde(skip)]
    pub original: Option<Arc<[u8]>>,
}

#[derive(Serialize, Deserialize)]
pub struct Session {
    pub active: usize,
    pub courses: Vec<Course>,
}

#[derive(PartialEq)]
pub struct Stamp {
    pub active: usize,
    pub courses: Vec<(u64, usize, Option<u64>, Option<PathBuf>)>,
    pub draft: Option<Item>,
}

pub struct Store {
    sender: SyncSender<Session>,
    results: Receiver<io::Result<()>>,
    worker: JoinHandle<()>,
    stamp: Option<Stamp>,
}

impl Store {
    pub fn path() -> Option<PathBuf> {
        crate::settings::Settings::path().map(|path| path.with_file_name("TBI-Wan-session.zip"))
    }

    pub fn open(path: PathBuf) -> io::Result<(Self, io::Result<Option<Session>>)> {
        if let Some(parent) = path.parent().filter(|parent| !parent.as_os_str().is_empty()) {
            fs::create_dir_all(parent)?;
        }
        let lock = File::options().create(true).truncate(false).read(true).write(true)
            .open(path.with_extension("lock"))?;
        lock.try_lock().map_err(io::Error::other)?;
        let saved = read(&path);
        let (sender, jobs) = mpsc::sync_channel(1);
        let (report, results) = mpsc::channel();
        let worker = thread::Builder::new().name("sauvegarde-tbiwan".into()).spawn(move || {
            let _lock = lock;
            for session in jobs {
                let _ = report.send(write(&path, &session));
            }
        })?;
        Ok((Self { sender, results, worker, stamp: None }, saved))
    }

    pub fn poll(&mut self) -> Option<io::Error> {
        let error = self.results.try_iter().filter_map(Result::err).last();
        if error.is_some() { self.stamp = None; }
        error
    }

    pub fn pending(&self, stamp: &Stamp) -> bool {
        self.stamp.as_ref() != Some(stamp)
    }

    pub fn checkpoint(&mut self, session: Session, stamp: Stamp) {
        if self.sender.try_send(session).is_ok() { self.stamp = Some(stamp); }
    }

    pub fn finish(self, session: Session, stamp: &Stamp) -> io::Result<()> {
        if self.pending(stamp) {
            self.sender.send(session).map_err(io::Error::other)?;
        }
        drop(self.sender);
        self.worker.join().map_err(|_| io::Error::other("La sauvegarde automatique s’est arrêtée."))?;
        self.results.into_iter().last().unwrap_or(Ok(()))
    }
}

fn write(path: &Path, session: &Session) -> io::Result<()> {
    let directory = path.parent().unwrap_or(Path::new("."));
    let mut temporary = tempfile::NamedTempFile::new_in(directory)?;
    let mut archive = ZipWriter::new(temporary.as_file_mut());
    archive.start_file("session.json", SimpleFileOptions::default().compression_method(CompressionMethod::Deflated))?;
    serde_json::to_writer(&mut archive, session)?;
    for (index, course) in session.courses.iter().enumerate() {
        if let Some(original) = &course.original {
            archive.start_file(format!("source-{index}.flipchart"), SimpleFileOptions::default())?;
            archive.write_all(original)?;
        }
    }
    archive.finish()?;
    temporary.as_file().sync_all()?;
    temporary.persist(path).map_err(|error| error.error)?;
    Ok(())
}

fn read(path: &Path) -> io::Result<Option<Session>> {
    let file = match fs::File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    let mut archive = ZipArchive::new(file)?;
    let mut session: Session = serde_json::from_reader(archive.by_name("session.json")?.take(1024 * 1024 * 1024))?;
    if session.courses.is_empty() || session.courses.len() > TAB_LIMIT || session.active >= session.courses.len() {
        return Err(io::Error::other("Liste d’onglets invalide."));
    }
    for (index, course) in session.courses.iter_mut().enumerate() {
        course.document.validate().map_err(io::Error::other)?;
        if course.page >= course.document.pages.len() || course.revision >= u64::MAX - 2
            || course.source_revision.is_some_and(|revision| revision >= u64::MAX - 2) {
            return Err(io::Error::other("État du tableau invalide."));
        }
        if course.source_revision.is_some() {
            let mut source = archive.by_name(&format!("source-{index}.flipchart"))?;
            if source.size() > 128 * 1024 * 1024 { return Err(io::Error::other("Flipchart d’origine trop volumineux.")); }
            let mut original = Vec::new();
            source.read_to_end(&mut original)?;
            course.original = Some(original.into());
        }
    }
    Ok(Some(session))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restores_unsaved_tabs_active_page_and_original_file() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("profile").join("TBI-Wan-session.zip");
        let (store, initial) = Store::open(path.clone()).unwrap();
        assert!(initial.unwrap().is_none());
        assert!(Store::open(path.clone()).is_err());
        let stamp = Stamp { active: 0, courses: Vec::new(), draft: None };
        let mut document = Document::empty();
        document.pages.push(crate::document::Page::new(crate::document::Background::Grid));
        let course = Course { document: document.clone(), page: 1, revision: 3, saved_revision: None,
            filename: None, source_revision: Some(1), original: Some(Arc::from(&b"original"[..])) };
        store.finish(Session { active: 0, courses: vec![course] }, &stamp).unwrap();
        let saved = read(&path).unwrap().unwrap();
        assert_eq!(saved.courses[0].document, document);
        assert_eq!(saved.courses[0].page, 1);
        assert!(saved.courses[0].saved_revision.is_none());
        assert_eq!(saved.courses[0].original.as_deref(), Some(&b"original"[..]));
    }
}
