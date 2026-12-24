$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Runtime.WindowsRuntime
$null = [Windows.Storage.StorageFile, Windows.Storage, ContentType=WindowsRuntime]
$null = [Windows.Data.Pdf.PdfDocument, Windows.Data.Pdf, ContentType=WindowsRuntime]
$null = [Windows.Storage.Streams.InMemoryRandomAccessStream, Windows.Storage.Streams, ContentType=WindowsRuntime]
$null = [Windows.Graphics.Imaging.BitmapEncoder, Windows.Graphics.Imaging, ContentType=WindowsRuntime]
$taskWithResult = [System.WindowsRuntimeSystemExtensions].GetMethods() |
    Where-Object { $_.Name -eq 'AsTask' -and $_.IsGenericMethodDefinition -and $_.GetParameters().Length -eq 1 -and $_.GetParameters()[0].ParameterType.Name -eq 'IAsyncOperation`1' } |
    Select-Object -First 1
function Await-Result($Operation, [type]$ResultType) {
    $task = $taskWithResult.MakeGenericMethod($ResultType).Invoke($null, @($Operation))
    $task.GetAwaiter().GetResult()
}
$taskAction = [System.WindowsRuntimeSystemExtensions].GetMethods() |
    Where-Object { $_.Name -eq 'AsTask' -and !$_.IsGenericMethod -and $_.GetParameters().Length -eq 1 -and $_.GetParameters()[0].ParameterType.Name -eq 'IAsyncAction' } |
    Select-Object -First 1
$source = $env:TBIWAN_PDF_INPUT
if ($source.StartsWith('\\?\UNC\')) { $source = '\\' + $source.Substring(8) }
elseif ($source.StartsWith('\\?\')) { $source = $source.Substring(4) }
$file = Await-Result ([Windows.Storage.StorageFile]::GetFileFromPathAsync($source)) ([Windows.Storage.StorageFile])
$document = Await-Result ([Windows.Data.Pdf.PdfDocument]::LoadFromFileAsync($file)) ([Windows.Data.Pdf.PdfDocument])
$first = 0
$last = $document.PageCount
if ($env:TBIWAN_PDF_PAGE) {
    $last = [int]$env:TBIWAN_PDF_PAGE
    if ($last -lt 1 -or $last -gt $document.PageCount) { throw 'Page PDF hors limites.' }
    $first = $last - 1
} elseif ($last -gt 200 -or $last -lt 1) { throw 'Nombre de pages PDF hors limites.' }
for ($i = $first; $i -lt $last; $i++) {
    $page = $document.GetPage($i)
    $stream = [Windows.Storage.Streams.InMemoryRandomAccessStream]::new()
    try {
        $options = [Windows.Data.Pdf.PdfPageRenderOptions, Windows.Data.Pdf, ContentType=WindowsRuntime]::new()
        if ($env:TBIWAN_PDF_PAGE) {
            $options.BitmapEncoderId = [Windows.Graphics.Imaging.BitmapEncoder]::PngEncoderId
            $extension = 'png'
            $resolution = 3200
        } else {
            $options.BitmapEncoderId = [Windows.Graphics.Imaging.BitmapEncoder]::JpegEncoderId
            $extension = 'jpg'
            $resolution = 1800
        }
        $scale = $resolution / [Math]::Max($page.Size.Width, $page.Size.Height)
        $options.DestinationWidth = [uint32][Math]::Max(1, [Math]::Round($page.Size.Width * $scale))
        $operation = $page.RenderToStreamAsync($stream, $options)
        $task = $taskAction.Invoke($null, @($operation))
        $null = $task.GetAwaiter().GetResult()
        $stream.Seek(0)
        $inputStream = [System.IO.WindowsRuntimeStreamExtensions]::AsStreamForRead($stream)
        $destination = [IO.File]::Create((Join-Path $env:TBIWAN_PDF_OUTPUT ('page-{0:d3}.{1}' -f ($i+1), $extension)))
        try { $inputStream.CopyTo($destination) }
        finally { $destination.Dispose(); $inputStream.Dispose() }
    } finally { $stream.Dispose(); $page.Dispose() }
}
