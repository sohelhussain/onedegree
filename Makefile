.PHONY: help db-up db-down db-logs dev dev-lan dev-mail dev-api dev-api-neon dev-web stop build check clean seed seed-history e2e ci

# Default target
help:
	@echo "========================================================================"
	@echo " 1degree (1degree.fit) — Development Automation Commands"
	@echo "========================================================================"
	@echo "  make db-up         Start PostgreSQL 16 container via Docker Compose"
	@echo "  make db-down       Stop PostgreSQL container"
	@echo "  make db-logs       View live PostgreSQL container logs"
	@echo "  make dev           Start both API and Web servers (console mailer)"
	@echo "  make dev-lan       Expose API and Web on local Wi-Fi IP for phone testing"
	@echo "  make dev-mail      Start API (MAILER=resend) and Web servers for real emails"
	@echo "  make stop          Stop both API and Web servers"
	@echo "  make dev-api       Run Rust Axum API with local Docker PostgreSQL"
	@echo "  make dev-api-neon  Run Rust Axum API with Neon PostgreSQL"
	@echo "  make dev-web       Run Next.js 16 Web App (http://localhost:3000)"
	@echo "  make check         Verify compilation of both api and web"
	@echo "  make build         Build release artifacts for both api and web"
	@echo "  make clean         Remove target and node_modules artifacts"
	@echo "  make seed          Seed sample goals for latest local user"
	@echo "  make seed-history  Seed 400 days of synthetic stats history locally (optional EMAIL=addr)"
	@echo "  make e2e           Run Playwright suite under caffeinate -di"
	@echo "  make ci            Run full CI checks locally in CI order (without browser install)"
	@echo "========================================================================"

# Database Commands
db-up:
	docker compose up -d postgres

db-down:
	docker compose down

db-logs:
	docker compose logs -f postgres

# Development Commands
dev: db-up
	@echo "Starting 1degree API (port 8080) and Web (port 3000)..."
	@echo "✓ API  → http://localhost:8080"
	@echo "✓ Web  → http://localhost:3000"
	@echo "✓ Docs → http://localhost:8080/v1/swagger-ui/"
	@echo "Press Ctrl+C or run 'make stop' to stop both servers."
	@set -m; \
	api_pid=""; web_pid=""; \
	cleanup() { \
		trap - INT TERM; \
		echo ""; \
		echo "Stopping API and Web servers..."; \
		if [ -n "$$api_pid" ]; then kill -TERM -$$api_pid 2>/dev/null || kill -TERM $$api_pid 2>/dev/null || true; fi; \
		if [ -n "$$web_pid" ]; then kill -TERM -$$web_pid 2>/dev/null || kill -TERM $$web_pid 2>/dev/null || true; fi; \
		wait 2>/dev/null || true; \
		exit 0; \
	}; \
	trap cleanup INT TERM; \
	(cd api && exec cargo run) & \
	api_pid=$$!; \
	(cd web && exec pnpm dev) & \
	web_pid=$$!; \
	wait

dev-lan:
	@set -e; \
	app_env="$$APP_ENV"; \
	if [ -z "$$app_env" ] && [ -f api/.env ]; then \
		app_env=$$(grep -E '^APP_ENV=' api/.env | tail -n1 | cut -d'=' -f2- | tr -d '\r' | sed 's/^[[:space:]]*//;s/[[:space:]]*$$//;s/^"//;s/"$$//;s/^'"'"'//;s/'"'"'$$//'); \
	fi; \
	if [ -z "$$app_env" ] && [ -f .env ]; then \
		app_env=$$(grep -E '^APP_ENV=' .env | tail -n1 | cut -d'=' -f2- | tr -d '\r' | sed 's/^[[:space:]]*//;s/[[:space:]]*$$//;s/^"//;s/"$$//;s/^'"'"'//;s/'"'"'$$//'); \
	fi; \
	case "$$app_env" in \
		development|local) ;; \
		*) echo "Error: make dev-lan refuses to run unless APP_ENV is 'development' or 'local' (got '$${app_env:-unset}')." >&2; exit 1 ;; \
	esac; \
	lan_ip=$$(ipconfig getifaddr en0 2>/dev/null || true); \
	if [ -z "$$lan_ip" ]; then \
		lan_ip=$$(ipconfig getifaddr en1 2>/dev/null || true); \
	fi; \
	if [ -z "$$lan_ip" ]; then \
		echo "Error: Could not detect Wi-Fi IPv4 address on en0 or en1. Connect to Wi-Fi and retry." >&2; \
		exit 1; \
	fi; \
	docker compose up -d postgres; \
	echo "========================================================================"; \
	echo "WARNING: Use trusted Wi-Fi only — API (8080) and Web (3000) will accept LAN traffic."; \
	echo "NOTE: Google sign-in cannot work on an IP address, so use email sign-in on the phone."; \
	echo "✓ Phone URL → http://$$lan_ip:3000"; \
	echo "✓ API URL   → http://$$lan_ip:8080"; \
	echo "========================================================================"; \
	set -m; \
	api_pid=""; web_pid=""; \
	cleanup() { \
		trap - INT TERM; \
		echo ""; \
		echo "Stopping API and Web servers..."; \
		if [ -n "$$api_pid" ]; then kill -TERM -$$api_pid 2>/dev/null || kill -TERM $$api_pid 2>/dev/null || true; fi; \
		if [ -n "$$web_pid" ]; then kill -TERM -$$web_pid 2>/dev/null || kill -TERM $$web_pid 2>/dev/null || true; fi; \
		wait 2>/dev/null || true; \
		exit 0; \
	}; \
	trap cleanup INT TERM; \
	(cd api && HOST=0.0.0.0 CORS_ORIGIN="http://$$lan_ip:3000" WEB_BASE_URL="http://$$lan_ip:3000" exec cargo run) & \
	api_pid=$$!; \
	(cd web && NEXT_PUBLIC_API_URL="http://$$lan_ip:8080" DEV_LAN_HOST="$$lan_ip" exec pnpm exec next dev -H 0.0.0.0) & \
	web_pid=$$!; \
	wait

dev-mail: db-up
	@set -e; \
	if [ ! -f api/.env ]; then \
		echo "Error: api/.env not found. Copy api/.env.example to api/.env and configure RESEND_API_KEY and MAIL_FROM."; \
		exit 1; \
	fi; \
	resend_key=$$(grep -E '^RESEND_API_KEY=' api/.env | tail -n1 | cut -d'=' -f2- | tr -d '\r' | sed 's/^[[:space:]]*//;s/[[:space:]]*$$//;s/^"//;s/"$$//;s/^'"'"'//;s/'"'"'$$//'); \
	mail_from=$$(grep -E '^MAIL_FROM=' api/.env | tail -n1 | cut -d'=' -f2- | tr -d '\r' | sed 's/^[[:space:]]*//;s/[[:space:]]*$$//;s/^"//;s/"$$//;s/^'"'"'//;s/'"'"'$$//'); \
	if [ -z "$$resend_key" ] || [ -z "$$mail_from" ]; then \
		echo "Error: RESEND_API_KEY and MAIL_FROM must both be non-empty in api/.env to run make dev-mail."; \
		exit 1; \
	fi
	@echo "Starting 1degree API with Resend mailer (port 8080) and Web (port 3000)..."
	@echo "Resend test mode: emails only reach the Resend account address until a domain is verified."
	@echo "✓ API  → http://localhost:8080"
	@echo "✓ Web  → http://localhost:3000"
	@echo "✓ Docs → http://localhost:8080/v1/swagger-ui/"
	@echo "Press Ctrl+C or run 'make stop' to stop both servers."
	@set -m; \
	api_pid=""; web_pid=""; \
	cleanup() { \
		trap - INT TERM; \
		echo ""; \
		echo "Stopping API and Web servers..."; \
		if [ -n "$$api_pid" ]; then kill -TERM -$$api_pid 2>/dev/null || kill -TERM $$api_pid 2>/dev/null || true; fi; \
		if [ -n "$$web_pid" ]; then kill -TERM -$$web_pid 2>/dev/null || kill -TERM $$web_pid 2>/dev/null || true; fi; \
		wait 2>/dev/null || true; \
		exit 0; \
	}; \
	trap cleanup INT TERM; \
	(cd api && MAILER=resend exec cargo run) & \
	api_pid=$$!; \
	(cd web && exec pnpm dev) & \
	web_pid=$$!; \
	wait

stop:
	@stopped=""; \
	for port in 8080 3000; do \
		pids=$$(lsof -ti tcp:$$port -sTCP:LISTEN 2>/dev/null || true); \
		if [ -n "$$pids" ]; then \
			echo "Stopping listener on port $$port..."; \
			kill $$pids 2>/dev/null || true; \
			waited=0; \
			while [ $$waited -lt 15 ]; do \
				rem=$$(lsof -ti tcp:$$port -sTCP:LISTEN 2>/dev/null || true); \
				if [ -z "$$rem" ]; then break; fi; \
				sleep 0.2; \
				waited=$$((waited + 1)); \
			done; \
			rem=$$(lsof -ti tcp:$$port -sTCP:LISTEN 2>/dev/null || true); \
			if [ -n "$$rem" ]; then \
				echo "Listener on port $$port still active after 3s; sending SIGKILL..."; \
				kill -9 $$rem 2>/dev/null || true; \
			fi; \
			echo "✓ Stopped server on port $$port."; \
			stopped="$$stopped $$port"; \
		fi; \
	done; \
	if [ -z "$$stopped" ]; then \
		echo "No listeners running on ports 8080 or 3000."; \
	fi

dev-api:
	cd api && cargo run

# Build offline with no secrets in env so dependency build scripts never see DATABASE_URL.
dev-api-neon:
	@echo "Starting 1degree API connected to Neon PostgreSQL..."
	@env -u DATABASE_URL -u DATABASE_URL_NEON -u JWT_SECRET -u RESEND_API_KEY SQLX_OFFLINE=true cargo build --manifest-path api/Cargo.toml
	@set -e; \
	NEON_URL=$$(grep -E '^DATABASE_URL_NEON=' api/.env 2>/dev/null | head -n1 | cut -d'=' -f2-); \
	if [ -z "$$NEON_URL" ]; then \
		NEON_URL=$$(grep -E '^DATABASE_URL_NEON=' .env 2>/dev/null | head -n1 | cut -d'=' -f2-); \
	fi; \
	if [ -z "$$NEON_URL" ]; then \
		echo "Error: DATABASE_URL_NEON not found in api/.env or .env"; \
		exit 1; \
	fi; \
	if [ -f api/.env ]; then \
		cd api && DATABASE_URL="$$NEON_URL" exec ./target/debug/api; \
	else \
		DATABASE_URL="$$NEON_URL" exec api/target/debug/api; \
	fi

dev-web:
	cd web && pnpm dev

# Verification & Build Commands
check:
	cd api && cargo check
	cd web && pnpm build

build:
	cd api && cargo build --release
	cd web && pnpm build

clean:
	cd api && cargo clean
	rm -rf web/.next

seed:
	@if [ -n "$(EMAIL)" ]; then \
		cd api && SQLX_OFFLINE=true SEED_USER_EMAIL="$(EMAIL)" cargo run --bin seed; \
	else \
		cd api && SQLX_OFFLINE=true cargo run --bin seed; \
	fi

seed-history:
	@if [ -n "$(EMAIL)" ]; then \
		cd api && SQLX_OFFLINE=true SEED_USER_EMAIL="$(EMAIL)" cargo run --bin seed -- --history; \
	else \
		cd api && SQLX_OFFLINE=true cargo run --bin seed -- --history; \
	fi

e2e:
	@command -v caffeinate >/dev/null 2>&1 || { echo "Error: caffeinate is required on macOS to keep the display awake during WebKit E2E tests." >&2; exit 1; }
	cd web && caffeinate -di pnpm exec playwright test

ci:
	@set -eu; \
	if [ -n "$${DATABASE_URL:-}" ] && ! echo "$$DATABASE_URL" | grep -qE '(@|//)(localhost|127\.0\.0\.1)(:|/|$$)'; then \
		echo "Error: make ci refuses non-local DATABASE_URL." >&2; exit 1; \
	fi; \
	rustc --version; \
	rust_ver=$$(rustc --version | awk '{print $$2}'); \
	if [ "$$(printf '%s\n' "1.85.0" "$$rust_ver" | sort -V | head -n1)" != "1.85.0" ]; then \
		echo "Error: Rust $$rust_ver is older than required 1.85.0 for edition 2024." >&2; exit 1; \
	fi; \
	jwt_secret=$$(openssl rand -hex 32); \
	export APP_ENV=test; \
	export DATABASE_URL="postgres://postgres:postgres@127.0.0.1:5432/onedegree"; \
	export CORS_ORIGIN="http://localhost:3000"; \
	export WEB_BASE_URL="http://localhost:3000"; \
	export GOOGLE_CLIENT_ID="ci-fake-google-client-id.apps.googleusercontent.com"; \
	export ADMIN_EMAILS="ci-admin@example.test"; \
	export JWT_SECRET="$$jwt_secret"; \
	export NEXT_PUBLIC_API_URL="http://localhost:8080/v1"; \
	export NEXT_PUBLIC_GOOGLE_CLIENT_ID="ci-fake-google-client-id.apps.googleusercontent.com"; \
	export NEXT_PUBLIC_ENABLE_EMAIL_AUTH="true"; \
	docker compose up -d --wait postgres; \
	echo "=== [1/4] API checks ==="; \
	(cd api && MAILER=console cargo fmt --check && \
		MAILER=console SQLX_OFFLINE=true cargo clippy --all-targets -- -D warnings && \
		cargo sqlx migrate run && \
		cargo sqlx prepare --check -- --tests && \
		MAILER=console cargo test -- --test-threads=1); \
	echo "=== [2/4] Web checks ==="; \
	(cd web && pnpm install --frozen-lockfile --ignore-scripts && \
		pnpm lint && pnpm build && \
		node --test src/components/today/day-complete-model.test.ts src/lib/sound-and-timer.test.ts src/lib/dev-origins.test.ts); \
	echo "=== [3/4] E2E Chromium (production web + test API) ==="; \
	(cd api && SQLX_OFFLINE=true cargo build); \
	outbox="/tmp/onedegree-mail-outbox.jsonl"; \
	rm -f "$$outbox"; \
	( \
		api_pid=""; web_pid=""; \
		cleanup() { \
			[ -n "$$api_pid" ] && kill "$$api_pid" 2>/dev/null || true; \
			[ -n "$$web_pid" ] && kill "$$web_pid" 2>/dev/null || true; \
			wait 2>/dev/null || true; \
		}; \
		trap cleanup EXIT INT TERM; \
		MAILER=file MAIL_OUTBOX_PATH="$$outbox" ./api/target/debug/api > /tmp/local-ci-api.log 2>&1 & \
		api_pid=$$!; \
		pnpm --dir web start > /tmp/local-ci-web.log 2>&1 & \
		web_pid=$$!; \
		i=0; while [ $$i -lt 40 ]; do curl -sf http://127.0.0.1:8080/health >/dev/null && break; i=$$((i+1)); sleep 1; done; \
		curl -sf http://127.0.0.1:8080/health >/dev/null; \
		i=0; while [ $$i -lt 30 ]; do curl -sf http://127.0.0.1:3000/login >/dev/null && break; i=$$((i+1)); sleep 1; done; \
		curl -sf http://127.0.0.1:3000/login >/dev/null; \
		PW_EXPECT_PROD_CSP=1 pnpm --dir web exec playwright test --project=chromium; \
	); \
	echo "=== [4/4] Dependency audit ==="; \
	if command -v cargo-audit >/dev/null 2>&1; then \
		(cd api && cargo audit); \
	else \
		echo "Notice: cargo-audit not installed locally (runs in CI audit job)."; \
	fi; \
	(cd web && pnpm audit --prod --audit-level=high)
