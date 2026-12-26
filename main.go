package main

import (
	"embed"
	"log"
	"os"
	"path/filepath"
	"runtime"

	"github.com/wailsapp/wails/v3/pkg/application"

	rsmodels "waterdelivery/desktop/internal/routesort/models"
)

//go:embed all:frontend/dist
var assets embed.FS

func init() {
	application.RegisterEvent[rsmodels.Progress]("sort-progress")
}

// defaultDBURL задаётся при сборке через -ldflags "-X main.defaultDBURL=..."
var defaultDBURL = ""

func dataDir() string {
	if v := os.Getenv("WD_DATA_DIR"); v != "" {
		return v
	}
	if runtime.GOOS == "android" {
		// Совпадает с context.dataDir приложения ru.ordercontrol.waterdelivery:
		// сохраняет уже загруженный снимок, токен и очередь outbox.
		return "/data/user/0/ru.ordercontrol.waterdelivery"
	}
	base, err := os.UserConfigDir()
	if err != nil || base == "" {
		base = "."
	}
	return filepath.Join(base, "ru.ordercontrol.waterdelivery")
}

func main() {
	svc, err := NewService(dataDir())
	if err != nil {
		log.Fatal(err)
	}
	defer svc.Close()

	app := application.New(application.Options{
		Name:        "WaterDelivery",
		Description: "Заказы воды - рабочее место диспетчера",
		Services: []application.Service{
			application.NewService(svc),
		},
		Assets: application.AssetOptions{
			Handler: application.AssetFileServerFS(assets),
		},
		Mac: application.MacOptions{
			ApplicationShouldTerminateAfterLastWindowClosed: true,
		},
	})

	opts := application.WebviewWindowOptions{
		Title:            "Заказы воды - диспетчер",
		Width:            1440,
		Height:           900,
		MinWidth:         960,
		MinHeight:        640,
		BackgroundColour: application.NewRGB(238, 243, 247),
		URL:              "/",
	}
	if runtime.GOOS == "android" {
		app.Window.NewWithOptions(opts)
	} else {
		app.Window.NewWithOptions(opts)
	}

	if err := app.Run(); err != nil {
		log.Fatal(err)
	}
}
