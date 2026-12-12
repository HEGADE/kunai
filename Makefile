# Kunai build and release.

VERSION   ?= $(shell git describe --tags --always 2>/dev/null || echo dev)
PLATFORMS := linux-amd64 linux-arm64 darwin-amd64 darwin-arm64
HOST      ?= user@your-hub
# CHANNEL is "stable" for tagged releases and "nightly" for the nightly channel;
# it decides which release the self-updater pulls from at runtime.
CHANNEL   ?= stable
# KUNAI_TELEMETRY_KEY is the install count's public project key
# (internal/telemetry), read from the environment. Unset, as it is for any
# build but the release workflows, the binary sends nothing.
KUNAI_TELEMETRY_KEY ?=
LDFLAGS   := -s -w -X 'github.com/hegade/kunai/internal/server.buildVersion=$(VERSION)' -X 'github.com/hegade/kunai/internal/server.buildChannel=$(CHANNEL)' -X 'github.com/hegade/kunai/internal/telemetry.key=$(KUNAI_TELEMETRY_KEY)'
# Tailscale features the tailnet device does not use; see tailscale.tags.
TAGS      := $(shell grep -v '^\#' tailscale.tags | grep -v '^$$' | tr '\n' ',' | sed 's/,$$//')

.PHONY: build web bin release mac-server deploy test clean
GO        ?= go

## build: web app + local binary
build: web bin

web:
	cd web && npm install --no-fund --no-audit && npm run build

bin:
	CGO_ENABLED=0 go build -tags "$(TAGS)" -ldflags="$(LDFLAGS)" -o kunai ./cmd/kunai

## release: cross-compile every platform into dist/ (embeds the current web build)
release: web
	rm -rf dist && mkdir -p dist
	for p in $(PLATFORMS); do \
		GOOS=$${p%-*} GOARCH=$${p#*-} CGO_ENABLED=0 \
		go build -tags "$(TAGS)" -ldflags="$(LDFLAGS)" -o dist/kunai-$$p ./cmd/kunai || exit 1; \
	done
	cp install.sh dist/
	ls -la dist/

## mac-server: the server kunai.app carries, darwin-arm64, written to $(OUT).
## Called by desktop/scripts/mac-bundle.sh; works from Linux too (CGO off).
## The app updates it, so it is always the stable channel's data dir and name.
mac-server:
	@test -n "$(OUT)" || { echo "set OUT=<path>"; exit 1; }
	GOOS=darwin GOARCH=arm64 CGO_ENABLED=0 $(GO) build -tags "$(TAGS)" -ldflags="$(LDFLAGS)" -o "$(OUT)" ./cmd/kunai

## deploy: push a fresh linux build to $(HOST) and restart the service
deploy:
	GOOS=linux GOARCH=amd64 CGO_ENABLED=0 go build -tags "$(TAGS)" -ldflags="$(LDFLAGS)" -o /tmp/kunai-linux-amd64 ./cmd/kunai
	scp /tmp/kunai-linux-amd64 $(HOST):~/kunai.new
	ssh $(HOST) 'export XDG_RUNTIME_DIR=/run/user/$$(id -u); T=$$HOME/.local/bin/kunai; [ -f "$$T" ] || T=$$HOME/kunai; chmod +x ~/kunai.new && mv ~/kunai.new "$$T" && systemctl --user restart kunai && systemctl --user is-active kunai'

test:
	go test ./...

clean:
	rm -rf dist kunai
