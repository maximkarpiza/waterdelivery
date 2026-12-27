# Переносит Kotlin-натив и ресурсы WaterDelivery из Go-версии в Tauri Android-проект.
# Запускать после `cargo tauri android init` (если gen/android пересоздан).
param(
    [string]$GoMain = "C:\projects\waterdelivery-go\build\android\app\src\main",
    [string]$TaMain = (Join-Path $PSScriptRoot "..\src-tauri\gen\android\app\src\main")
)
$ErrorActionPreference = "Stop"
$pkg = Join-Path $TaMain "java\ru\ordercontrol\waterdelivery"

foreach ($dir in "native", "sync", "update", "widget") {
    $dst = Join-Path $pkg $dir
    New-Item -ItemType Directory -Force -Path $dst | Out-Null
    Get-ChildItem (Join-Path $GoMain "java\ru\ordercontrol\waterdelivery\$dir") -Filter *.kt | ForEach-Object {
        Copy-Item $_.FullName (Join-Path $dst $_.Name) -Force
    }
}

# R-класс теперь в namespace приложения (ru.ordercontrol.waterdelivery), а не com.wails.app
Get-ChildItem $pkg -Recurse -Filter *.kt | ForEach-Object {
    $text = Get-Content $_.FullName -Raw
    $new = $text.Replace("import com.wails.app.R", "import ru.ordercontrol.waterdelivery.R")
    $new = $new.Replace("import com.wails.app.MainActivity", "import ru.ordercontrol.waterdelivery.MainActivity")
    $new = $new.Replace("import com.wails.app.BuildConfig", "import ru.ordercontrol.waterdelivery.BuildConfig")
    $new = $new.Replace('System.loadLibrary("wails")', 'System.loadLibrary("waterdelivery_lib")')
    if ($new -ne $text) { Set-Content -Path $_.FullName -Value $new -Encoding UTF8 }
}

$res = Join-Path $TaMain "res"
New-Item -ItemType Directory -Force -Path (Join-Path $res "raw") | Out-Null
Copy-Item (Join-Path $GoMain "res\raw\water_notify.ogg") (Join-Path $res "raw\water_notify.ogg") -Force
Get-ChildItem (Join-Path $GoMain "res\drawable") -Filter *.xml | Where-Object { $_.Name -ne "ic_launcher_bg.xml" } | ForEach-Object {
    Copy-Item $_.FullName (Join-Path $res "drawable\$($_.Name)") -Force
}
Copy-Item (Join-Path $GoMain "res\layout\widget_orders.xml") (Join-Path $res "layout\widget_orders.xml") -Force
Copy-Item (Join-Path $GoMain "res\layout\widget_unprocessed.xml") (Join-Path $res "layout\widget_unprocessed.xml") -Force
Copy-Item (Join-Path $GoMain "res\xml\orders_widget_info.xml") (Join-Path $res "xml\orders_widget_info.xml") -Force
Copy-Item (Join-Path $GoMain "res\xml\unprocessed_widget_info.xml") (Join-Path $res "xml\unprocessed_widget_info.xml") -Force
Copy-Item (Join-Path $GoMain "res\xml\file_paths.xml") (Join-Path $res "xml\file_paths.xml") -Force

Copy-Item (Join-Path $GoMain "res\values\colors.xml") (Join-Path $res "values\colors.xml") -Force
$strings = @'
<?xml version="1.0" encoding="utf-8"?>
<resources>
    <string name="app_name">"WaterDelivery"</string>
    <string name="main_activity_title">"WaterDelivery"</string>

    <string name="widget_orders_description">Мои заказы</string>
    <string name="widget_unprocessed_description">Звонки за сегодня</string>
    <string name="widget_unprocessed_label">Звонки</string>
    <string name="widget_zero">0</string>
    <string name="widget_all_done">Всё доставлено</string>
    <string name="widget_waiting_one">Жду один заказ</string>
    <string name="widget_waiting_few">Жду пару заказов</string>
    <string name="widget_waiting_many">Много жду заказов</string>
    <string name="widget_answered">Взял %1$d</string>
    <string name="widget_missed">Не взял %1$d</string>
</resources>
'@
Set-Content -Path (Join-Path $res "values\strings.xml") -Value $strings -Encoding UTF8
Write-Host "Android native + resources synced"
