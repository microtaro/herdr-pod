//! The owner launches one STA codec for a paste or a conversion. Binary
//! input comes from Rust, never a path expanded in a PowerShell expression.
use super::*;

const ENCODE: &str = r#"
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing
[Console]::OutputEncoding = [System.Text.UTF8Encoding]::new($false)
function Encode-Image($bitmap,$jpeg) {
  [Console]::WriteLine("@size $($bitmap.Width) $($bitmap.Height)")
  $command = [Console]::ReadLine()
  for (;;) {
    if (!$command -or $command -eq 'stop') { return '' }
    $w,$h = $command.Split(',')
    $size = [Drawing.Rectangle]::new(0,0,[int]$w,[int]$h)
    $render = $null
    $graphics = $null
    $settings = $null
    $buffer = [IO.MemoryStream]::new()
    try {
      $image = $bitmap
      if ($jpeg -or $size.Width -ne $bitmap.Width -or $size.Height -ne $bitmap.Height) {
        $render = [Drawing.Bitmap]::new($size.Width, $size.Height)
        $graphics = [Drawing.Graphics]::FromImage($render)
        if ($jpeg) { $graphics.Clear([Drawing.Color]::White) }
        $graphics.InterpolationMode = [Drawing.Drawing2D.InterpolationMode]::HighQualityBicubic
        $graphics.PixelOffsetMode = [Drawing.Drawing2D.PixelOffsetMode]::HighQuality
        $graphics.DrawImage($bitmap,$size,0,0,$bitmap.Width,$bitmap.Height,[Drawing.GraphicsUnit]::Pixel)
        $image = $render
      }
      if ($jpeg) {
        $codec = [Drawing.Imaging.ImageCodecInfo]::GetImageEncoders() | Where-Object MimeType -eq 'image/jpeg' | Select-Object -First 1
        $settings = [Drawing.Imaging.EncoderParameters]::new(1)
        $settings.Param[0] = [Drawing.Imaging.EncoderParameter]::new([Drawing.Imaging.Encoder]::Quality,[long]85)
        $image.Save($buffer,$codec,$settings)
      } else {
        $image.Save($buffer,[Drawing.Imaging.ImageFormat]::Png)
      }
      [Console]::WriteLine("@bytes $($buffer.Length)")
      $next = [Console]::ReadLine()
      if ($next -eq 'ok') { return [Convert]::ToBase64String($buffer.ToArray()) }
      $command = $next
    } finally {
      if ($settings) { $settings.Dispose() }
      if ($graphics) { $graphics.Dispose() }
      if ($render) { $render.Dispose() }
      $buffer.Dispose()
    }
  }
}
"#;

const JPEG: &str = r#"
Add-Type -AssemblyName WindowsBase
Add-Type -AssemblyName PresentationCore
$reader = [IO.BinaryReader]::new([Console]::OpenStandardInput())
$orientation = $reader.ReadByte()
$size = $reader.ReadInt32()
$stream = [IO.MemoryStream]::new($reader.ReadBytes($size))
$bitmap = $null
try {
  if ($stream.Length -ne $size) { throw 'Incomplete image' }
  $decoder = [Windows.Media.Imaging.BitmapDecoder]::Create($stream,
    [Windows.Media.Imaging.BitmapCreateOptions]::PreservePixelFormat,
    [Windows.Media.Imaging.BitmapCacheOption]::OnDemand)
  if ($orientation -and $decoder.Frames.Count -ne 1) { throw 'Unexpected page count' }
  $frame = $decoder.Frames[0]
  $w = $frame.PixelWidth
  $h = $frame.PixelHeight
  if ($w -le 0 -or $h -le 0 -or [long]$w * $h -gt 64000000) { throw 'Invalid size' }
  $format = [Windows.Media.PixelFormats]::Bgra32
  if ($frame.ColorContexts -and $frame.ColorContexts.Count) {
    $srgb = [Windows.Media.ColorContext]::new($format)
    $image = [Windows.Media.Imaging.ColorConvertedBitmap]::new($frame, $frame.ColorContexts[0], $srgb, $format)
  } else {
    $image = [Windows.Media.Imaging.FormatConvertedBitmap]::new($frame, $format, $null, 0)
  }
  $bitmap = [Drawing.Bitmap]::new($w, $h, [Drawing.Imaging.PixelFormat]::Format32bppArgb)
  $bits = $bitmap.LockBits([Drawing.Rectangle]::new(0,0,$w,$h),
    [Drawing.Imaging.ImageLockMode]::WriteOnly, [Drawing.Imaging.PixelFormat]::Format32bppArgb)
  try {
    $image.CopyPixels([Windows.Int32Rect]::Empty, $bits.Scan0, [int]($bits.Stride * $h), $bits.Stride)
  } finally { $bitmap.UnlockBits($bits) }
  if ($orientation -ge 2) {
    $rotation = @(0,0,4,2,6,5,1,7,3)[$orientation]
    $bitmap.RotateFlip([Drawing.RotateFlipType]$rotation)
  }
  $result = @{ jpeg = Encode-Image $bitmap $true }
  [Console]::Write((ConvertTo-Json -Compress -InputObject $result))
} finally {
  if ($bitmap) { $bitmap.Dispose() }
  $stream.Dispose()
}
"#;

pub(super) fn windows(input: Option<(Vec<u8>, u16)>) -> Result<V> {
    #[cfg(windows)]
    let shell = PathBuf::from(env::var_os("SystemRoot").context("Windows の場所が不明です")?)
        .join("System32/WindowsPowerShell/v1.0/powershell.exe");
    #[cfg(not(windows))]
    let shell = PathBuf::from("/mnt/c/Windows/System32/WindowsPowerShell/v1.0/powershell.exe");
    ensure!(
        shell.is_absolute() && shell.is_file(),
        "画像やファイルは＋またはドロップで追加してください。"
    );
    let jpeg = input.is_some();
    let script = [ENCODE, if jpeg { JPEG } else { READ }]
        .concat()
        .encode_utf16()
        .flat_map(u16::to_le_bytes)
        .collect::<Vec<_>>();
    let mut command = Command::new(shell);
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut command, 0x08000000);
    let mut child = command
        .args(["-NoProfile", "-NonInteractive", "-STA", "-EncodedCommand"])
        .arg(STANDARD.encode(script))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let mut write = child.stdin.take().context("画像の変換に失敗しました。")?;
    let read = BufReader::new(child.stdout.take().context("画像を読み取れません。")?);
    let (tx, rx) = std::sync::mpsc::channel();
    thread::spawn(move || {
        let work = || -> Result<V> {
            if let Some((bytes, orientation)) = input {
                write.write_all(&[orientation as u8])?;
                write.write_all(&(bytes.len() as i32).to_le_bytes())?;
                write.write_all(&bytes)?;
                write.flush()?;
            }
            convert::exchange(read, write, jpeg)
        };
        let _ = tx.send(work());
    });
    let result = rx.recv_timeout(Duration::from_secs(60));
    if !matches!(&result, Ok(Ok(_))) {
        let _ = child.kill();
    }
    let status = child.wait()?;
    ensure!(
        status.success(),
        "画像を読み取れません。もう一度お試しください。"
    );
    result.context("画像の変換が時間内に完了しませんでした。")?
}

// Restrict the optional decoder to an explicitly chosen local image. A failed
// mount/read leaves the original path untouched, with no background write.
pub(super) fn convert_file(dir: &Path, path: &Path) -> Result<V> {
    use std::io::Read;
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    ensure!(
        path.is_absolute() && matches!(ext.as_str(), "tif" | "tiff" | "heic" | "heif"),
        "画像の保存場所を確認してください。"
    );
    let owned = path.to_owned();
    let (tx, rx) = std::sync::mpsc::channel();
    thread::spawn(move || {
        let read = || -> Result<Vec<u8>> {
            let metadata = fs::metadata(&owned)?;
            ensure!(
                metadata.is_file() && metadata.len() <= convert::SOURCE_MAX as u64,
                "画像が大きすぎます。"
            );
            let mut bytes = Vec::with_capacity(metadata.len() as usize);
            fs::File::open(owned)?
                .take(convert::SOURCE_MAX as u64 + 1)
                .read_to_end(&mut bytes)?;
            Ok(bytes)
        };
        let _ = tx.send(read());
    });
    let data = rx.recv_timeout(Duration::from_secs(60))??;
    convert::convert(dir, path, data, |bytes, orientation| {
        windows(Some((bytes, orientation)))
    })
}
