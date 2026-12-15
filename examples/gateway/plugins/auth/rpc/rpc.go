// Package rpc calls a service's message over HTTP, as laravel-archipelago-rpc-http serves it:
// POST {host}/{service}/rpc/{version}/{message} with {"payload": …}, signed with the caller's Ed25519 key over its
// name, the timestamp, the path, the body and the context, which carries a new call-id.
package rpc

import (
	"bytes"
	"crypto/ed25519"
	"crypto/rand"
	"encoding/binary"
	"encoding/hex"
	"encoding/json"
	"errors"
	"fmt"
	"net/http"
	"strconv"
	"strings"
	"time"
)

// domain starts every signed message, so that a signature can't be taken for a signature of anything else.
const domain = "archipelago-rpc-v1"

// Client calls the messages of the services behind Host, under the name Caller, signing them with its key.
type Client struct {
	Host   string
	Caller string
	HTTP   *http.Client
	key    ed25519.PrivateKey
}

// NewClient reads signKey, RPC_SIGN_KEY in hex, once: a wrong key stops the gateway from starting.
func NewClient(host, caller, signKey string, client *http.Client) (Client, error) {
	seed, err := hex.DecodeString(signKey)
	if err != nil || len(seed) != ed25519.SeedSize {
		return Client{}, errors.New("rpc: the sign key must be 32 bytes in hex")
	}

	return Client{Host: host, Caller: caller, HTTP: client, key: ed25519.NewKeyFromSeed(seed)}, nil
}

// Call sends a message and returns the service's answer; false when it answers 404 (nothing to say),
// refuses, or cannot be reached.
func (c Client) Call(service string, version int, message string, payload any, now time.Time) (json.RawMessage, bool) {
	path := fmt.Sprintf("/%s/rpc/%d/%s", service, version, message)

	body, err := json.Marshal(map[string]any{"payload": payload})
	if err != nil {
		return nil, false
	}

	id, ok := newCallID()
	if !ok {
		return nil, false
	}

	timestamp := strconv.FormatInt(now.Unix(), 10)
	// each call carries its own identifier
	context, err := json.Marshal(map[string]string{"call-id": id})
	if err != nil {
		return nil, false
	}

	signature := ed25519.Sign(c.key, Signed(c.Caller, timestamp, path, body, context))

	request, err := http.NewRequest(http.MethodPost, strings.TrimRight(c.Host, "/")+path, bytes.NewReader(body))
	if err != nil {
		return nil, false
	}
	request.Header.Set("Content-Type", "application/json")
	request.Header.Set("Accept", "application/json")
	request.Header.Set("X-Rpc-Caller", c.Caller)
	request.Header.Set("X-Rpc-Timestamp", timestamp)
	request.Header.Set("X-Rpc-Context", string(context))
	request.Header.Set("X-Rpc-Signature", hex.EncodeToString(signature))

	response, err := c.HTTP.Do(request)
	if err != nil {
		return nil, false
	}
	defer response.Body.Close()

	if response.StatusCode != http.StatusOK {
		return nil, false
	}

	var answer json.RawMessage
	if json.NewDecoder(response.Body).Decode(&answer) != nil {
		return nil, false
	}

	return answer, true
}

// Signed is what the signature covers: the domain, then each field after its length on eight bytes, so that no
// field can borrow bytes from the next one.
func Signed(caller, timestamp, path string, body, context []byte) []byte {
	signed := []byte(domain)
	for _, field := range [][]byte{[]byte(caller), []byte(timestamp), []byte(path), body, context} {
		signed = binary.BigEndian.AppendUint64(signed, uint64(len(field)))
		signed = append(signed, field...)
	}

	return signed
}

// newCallID returns a version 4 UUID.
func newCallID() (string, bool) {
	raw := make([]byte, 16)
	if _, err := rand.Read(raw); err != nil {
		return "", false
	}
	raw[6] = raw[6]&0x0f | 0x40
	raw[8] = raw[8]&0x3f | 0x80

	text := hex.EncodeToString(raw)

	return text[0:8] + "-" + text[8:12] + "-" + text[12:16] + "-" + text[16:20] + "-" + text[20:], true
}
