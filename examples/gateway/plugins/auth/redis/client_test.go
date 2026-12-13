package redis

import (
	"testing"
	"time"

	"github.com/acme/gatewayauth/redis/redistest"
)

func TestItReadsAKeyInTheDatabaseItSelects(t *testing.T) {
	address := redistest.Serve(t, map[string]string{"1:iam:token:abc": "42"})
	server := Server{Address: address, User: "gateway", Password: "secret", Database: 1, Timeout: time.Second}

	value, found, err := server.Get("iam:token:abc")
	if err != nil || !found || value != "42" {
		t.Fatalf("value %q, found %v, err %v", value, found, err)
	}

	if _, found, _ := server.Get("iam:token:def"); found {
		t.Fatal("a missing key was found")
	}
}

func TestItReportsARefusal(t *testing.T) {
	address := redistest.Serve(t, map[string]string{})
	server := Server{Address: address, User: "intruder", Password: "x", Database: 1, Timeout: time.Second}

	if _, _, err := server.Get("iam:token:abc"); err == nil {
		t.Fatal("a refused AUTH went unnoticed")
	}
}
