//go:build android

package main

import "encoding/json"

func orderBridgeAfterSync(snapshot json.RawMessage, list []outboxRow) {
	if orderIDs := orderIDsFromOutbox(list); len(orderIDs) > 0 {
		bridgeOrders(snapshot, orderIDs)
	}
}
