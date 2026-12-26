//go:build !android

package main

import "encoding/json"

func orderBridgeAfterSync(json.RawMessage, []outboxRow) {}
