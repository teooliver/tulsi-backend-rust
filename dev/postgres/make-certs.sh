#!/bin/sh
# Creates the TLS certificates the local Postgres containers serve, so local
# development connects with sslmode=verify-full like production does on Neon.
# Run by the `certs` service in docker-compose.yml; writes to /certs, which is
# the git-ignored .dev-certs/ folder at the repo root.
#
#   ca.crt      local-only certificate authority; clients pass it as sslrootcert
#   server.crt  Postgres server certificate, valid for localhost, db, db-test
#               and 127.0.0.1, signed by the CA above
#   server.key  its private key
#
# The CA's private key is deleted once the server certificate is signed, so
# nothing else can ever be signed by this CA. To start over (e.g. to add a
# hostname), delete .dev-certs/ and run `docker compose up` again.
set -eu
cd /certs

if [ -f ca.crt ] && [ -f server.crt ] && [ -f server.key ]; then
    echo "Dev certificates already exist in .dev-certs/"
    exit 0
fi

apk add --no-cache openssl >/dev/null

cat > ca.ext <<'EXT'
basicConstraints = critical, CA:TRUE
keyUsage = critical, keyCertSign, cRLSign
subjectKeyIdentifier = hash
EXT

cat > server.ext <<'EXT'
basicConstraints = CA:FALSE
keyUsage = critical, digitalSignature, keyEncipherment
extendedKeyUsage = serverAuth
subjectAltName = DNS:localhost, DNS:db, DNS:db-test, IP:127.0.0.1
authorityKeyIdentifier = keyid
EXT

openssl genrsa -out ca.key 2048 2>/dev/null
openssl req -new -key ca.key -subj "/CN=Tulsi local dev CA" -out ca.csr
openssl x509 -req -in ca.csr -signkey ca.key -days 3650 -extfile ca.ext -out ca.crt 2>/dev/null

openssl genrsa -out server.key 2048 2>/dev/null
openssl req -new -key server.key -subj "/CN=localhost" -out server.csr
openssl x509 -req -in server.csr -CA ca.crt -CAkey ca.key -CAcreateserial \
    -days 3650 -extfile server.ext -out server.crt 2>/dev/null

rm -f ca.key ca.csr server.csr ca.ext server.ext ca.srl
chmod 644 ca.crt server.crt server.key

# Give the files to whoever owns the folder on the host, so a Linux user can
# delete them without sudo.
chown "$(stat -c %u:%g /certs)" ca.crt server.crt server.key

echo "Created dev certificates in .dev-certs/"
