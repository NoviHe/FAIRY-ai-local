use std::{
    fs::OpenOptions,
    io::Read,
    path::{Component, Path},
};

use windows::{
    Graphics::Imaging::{BitmapBounds, BitmapDecoder, BitmapTransform, ExifOrientationMode},
    Media::Ocr::OcrEngine,
    Storage::Streams::{DataWriter, InMemoryRandomAccessStream},
    Win32::{
        Storage::FileSystem::GetDriveTypeW,
        System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize, RoUninitialize},
    },
    core::{HSTRING, PCWSTR},
};

const MAX_IMAGE_BYTES: u64 = 20 * 1024 * 1024;
const MAX_IMAGE_DIMENSION: u32 = 16_384;
const MAX_OCR_DIMENSION: u32 = 1_280;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Crop {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

#[derive(Debug)]
pub enum OcrError {
    InvalidPath,
    InvalidImage,
    TooLarge,
    RuntimeUnavailable,
    LanguageUnavailable,
    Windows(windows::core::Error),
}

impl std::fmt::Display for OcrError {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidPath => output.write_str("Pilih gambar dari drive lokal."),
            Self::InvalidImage => output.write_str("Gambar screenshot tidak valid atau kosong."),
            Self::TooLarge => output.write_str("Gambar melebihi batas ukuran OCR."),
            Self::RuntimeUnavailable => {
                output.write_str("Windows OCR tidak tersedia pada perangkat ini.")
            }
            Self::LanguageUnavailable => {
                output.write_str("Paket bahasa OCR Windows tidak tersedia.")
            }
            Self::Windows(error) => write!(output, "Windows OCR gagal: {error}"),
        }
    }
}

impl std::error::Error for OcrError {}

impl From<windows::core::Error> for OcrError {
    fn from(error: windows::core::Error) -> Self {
        Self::Windows(error)
    }
}

struct WinRtApartment;

impl WinRtApartment {
    fn initialize() -> Result<Self, OcrError> {
        // S_FALSE means the thread was already initialized in this compatible mode.
        unsafe { RoInitialize(RO_INIT_MULTITHREADED) }.map_err(|_| OcrError::RuntimeUnavailable)?;
        Ok(Self)
    }
}

impl Drop for WinRtApartment {
    fn drop(&mut self) {
        unsafe { RoUninitialize() };
    }
}

/// OCR one image explicitly selected by the user. The file is opened read-only and is never copied.
pub fn recognize_screenshot(path: &Path, crop: Option<Crop>) -> Result<String, OcrError> {
    let drive_root = local_drive_root(path)?;
    let drive_root = HSTRING::from(drive_root);
    if !matches!(
        unsafe { GetDriveTypeW(PCWSTR(drive_root.as_ptr())) },
        2 | 3 | 5 | 6
    ) {
        return Err(OcrError::InvalidPath);
    }
    validate_path_syntax(path)?;
    ensure_no_reparse_ancestor(path)?;
    let path = path.canonicalize().map_err(|_| OcrError::InvalidPath)?;
    use std::os::windows::fs::{MetadataExt, OpenOptionsExt};

    let mut image = OpenOptions::new()
        .read(true)
        .custom_flags(0x0020_0000)
        .open(&path)
        .map_err(|_| OcrError::InvalidImage)?;
    let metadata = image.metadata().map_err(|_| OcrError::InvalidImage)?;
    if metadata.file_attributes() & 0x400 != 0 {
        return Err(OcrError::InvalidPath);
    }
    if !metadata.is_file() || metadata.len() == 0 {
        return Err(OcrError::InvalidImage);
    }
    if metadata.len() > MAX_IMAGE_BYTES {
        return Err(OcrError::TooLarge);
    }
    let mut bytes = Vec::with_capacity(metadata.len() as usize);
    image
        .by_ref()
        .take(MAX_IMAGE_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| OcrError::InvalidImage)?;
    if bytes.len() as u64 > MAX_IMAGE_BYTES {
        return Err(OcrError::TooLarge);
    }

    let _apartment = WinRtApartment::initialize()?;
    let stream = InMemoryRandomAccessStream::new()?;
    let writer = DataWriter::CreateDataWriter(&stream)?;
    writer.WriteBytes(&bytes)?;
    writer.StoreAsync()?.join()?;
    stream.Seek(0)?;
    let decoder = BitmapDecoder::CreateAsync(&stream)?.join()?;
    let width = decoder.PixelWidth()?;
    let height = decoder.PixelHeight()?;
    if width == 0 || height == 0 {
        return Err(OcrError::InvalidImage);
    }
    if width > MAX_IMAGE_DIMENSION || height > MAX_IMAGE_DIMENSION {
        return Err(OcrError::TooLarge);
    }
    let bounds = match crop {
        Some(crop)
            if crop.width > 0
                && crop.height > 0
                && crop
                    .x
                    .checked_add(crop.width)
                    .is_some_and(|right| right <= width)
                && crop
                    .y
                    .checked_add(crop.height)
                    .is_some_and(|bottom| bottom <= height) =>
        {
            if crop.width > MAX_OCR_DIMENSION || crop.height > MAX_OCR_DIMENSION {
                return Err(OcrError::TooLarge);
            }
            BitmapBounds {
                X: crop.x,
                Y: crop.y,
                Width: crop.width,
                Height: crop.height,
            }
        }
        Some(_) => return Err(OcrError::InvalidImage),
        None if width <= MAX_OCR_DIMENSION && height <= MAX_OCR_DIMENSION => BitmapBounds {
            X: 0,
            Y: 0,
            Width: width,
            Height: height,
        },
        None => return Err(OcrError::TooLarge),
    };

    let engine = OcrEngine::TryCreateFromUserProfileLanguages()
        .map_err(|_| OcrError::LanguageUnavailable)?;
    let transform = BitmapTransform::new()?;
    transform.SetBounds(bounds)?;
    let bitmap_operation = decoder.GetSoftwareBitmapTransformedAsync(
        windows::Graphics::Imaging::BitmapPixelFormat::Bgra8,
        windows::Graphics::Imaging::BitmapAlphaMode::Ignore,
        &transform,
        ExifOrientationMode::RespectExifOrientation,
        windows::Graphics::Imaging::ColorManagementMode::ColorManageToSRgb,
    )?;
    let bitmap = bitmap_operation.join()?;
    let result = engine.RecognizeAsync(&bitmap)?.join()?;
    let text = result.Text()?.to_string();
    Ok(text)
}

pub fn ocr_language() -> Result<String, OcrError> {
    let _apartment = WinRtApartment::initialize()?;
    let engine = OcrEngine::TryCreateFromUserProfileLanguages()
        .map_err(|_| OcrError::LanguageUnavailable)?;
    engine
        .RecognizerLanguage()
        .and_then(|language| language.LanguageTag())
        .map(|tag| tag.to_string())
        .map_err(OcrError::from)
}

fn local_drive_root(path: &Path) -> Result<String, OcrError> {
    use std::path::{Component, Prefix};

    match path.components().next() {
        Some(Component::Prefix(prefix)) => match prefix.kind() {
            Prefix::Disk(drive) | Prefix::VerbatimDisk(drive) => {
                Ok(format!("{}:\\", char::from(drive)))
            }
            _ => Err(OcrError::InvalidPath),
        },
        _ => Err(OcrError::InvalidPath),
    }
}

fn ensure_no_reparse_ancestor(path: &Path) -> Result<(), OcrError> {
    use std::os::windows::fs::MetadataExt;

    let ancestors: Vec<_> = path.ancestors().collect();
    for current in ancestors.into_iter().rev() {
        let metadata = std::fs::symlink_metadata(current).map_err(|_| OcrError::InvalidImage)?;
        if metadata.file_attributes() & 0x400 != 0 {
            return Err(OcrError::InvalidPath);
        }
    }
    Ok(())
}

fn validate_path_syntax(path: &Path) -> Result<(), OcrError> {
    if !path.is_absolute()
        || path.components().any(|component| match component {
            Component::ParentDir => true,
            Component::Normal(segment) => segment.to_string_lossy().contains(':'),
            _ => false,
        })
    {
        return Err(OcrError::InvalidPath);
    }
    Ok(())
}
