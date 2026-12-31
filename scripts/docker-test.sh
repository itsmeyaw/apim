#!/bin/sh
# Builds the image, then serves a mock from it and from a Dockerfile `mockaw dockerize` writes.
# Needs docker and curl. PLATFORM=linux/arm64 tests another architecture, emulated with QEMU.
set -eu
cd "$(dirname "$0")/.."
platform=${PLATFORM:-linux/$(docker version --format '{{.Server.Arch}}')}
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml)
image=mockaw-test:$$
# The name the generated Dockerfile starts from; not published, so the local build stands in.
published=ghcr.io/itsmeyaw/mockaw:$version
work=$(mktemp -d)
container=

cleanup() {
    [ -z "$container" ] || docker rm -f "$container" >/dev/null
    for tag in "$image-generated" "$published" "$image"; do
        docker image rm "$tag" >/dev/null 2>&1 || true
    done
    rm -rf "$work"
}
trap cleanup EXIT
trap 'exit 1' INT TERM

fail() {
    echo "FAIL: $1" >&2
    [ -z "$container" ] || docker logs "$container" >&2
    exit 1
}

# Starts a read-only container, asks for the mock and stops it with SIGTERM.
serves() {
    container=$(docker run -d --platform "$platform" --read-only -p 127.0.0.1::3000 "$@")
    address=$(docker port "$container" 3000)
    body=
    tries=0
    until body=$(curl -fsS --max-time 5 "http://$address/api/test" 2>/dev/null); do
        tries=$((tries + 1))
        [ "$tries" -lt 100 ] || fail "no answer from $address"
        sleep 0.3
    done
    [ "$body" = "served" ] || fail "answered $body"
    user=$(docker top "$container" -o pid,uid | awk 'END { print $2 }')
    [ "$user" = 65532 ] || fail "runs as user $user"
    docker stop -t 30 "$container" >/dev/null
    code=$(docker inspect --format '{{.State.ExitCode}}' "$container")
    [ "$code" = 0 ] || fail "SIGTERM ended it with code $code"
    log=$(docker logs "$container" 2>&1)
    case $log in
    *'"level":"error"'*) fail "logged an error" ;;
    *'"message":"Server started on port 3000"'*) ;;
    *) fail "did not log to stdout" ;;
    esac
    docker rm "$container" >/dev/null
    container=
}

cat >"$work/mock.json" <<'JSON'
{
  "uuid": "70d8639e-ef20-4d52-9749-c47d9ffc5c67",
  "lastMigration": 33,
  "name": "Docker test",
  "endpointPrefix": "api",
  "port": 3000,
  "hostname": "",
  "routes": [{
    "uuid": "61ec2669-447e-4b55-a22b-2a1fda1e8da3",
    "type": "http",
    "method": "get",
    "endpoint": "test",
    "responses": [{ "uuid": "88b0679d-7a00-4875-8d29-e66eece1b539", "body": "served" }]
  }],
  "rootChildren": [{ "type": "route", "uuid": "61ec2669-447e-4b55-a22b-2a1fda1e8da3" }]
}
JSON
chmod 644 "$work/mock.json"

docker build --platform "$platform" -t "$image" .
docker tag "$image" "$published"

echo "image: a mounted data file, as with Mockoon's image"
serves -v "$work/mock.json:/data/mock.json:ro" "$image" --data /data/mock.json

echo "dockerize: a generated Dockerfile builds and serves the mock"
docker run --rm --platform "$platform" --user "$(id -u):$(id -g)" -v "$work:/work" \
    --entrypoint mockaw "$image" \
    dockerize --data /work/mock.json --port 3000 --output /work/generated/Dockerfile
docker build --platform "$platform" -t "$image-generated" "$work/generated"
serves "$image-generated"

size=$(docker image inspect --format '{{.Size}}' "$image")
echo "PASS: $platform, image size as docker reports it: $size bytes"
