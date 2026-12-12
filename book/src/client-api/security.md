# Security and certificates

A secured RavenDB server accepts only HTTPS and identifies clients by their X.509 client
certificate. Give the store a `Certificate` and every request it sends presents that
certificate. What the certificate may do (which databases, admin or not) is configured on
the server.

Certificates are created, registered and deleted with server operations; see
[Server and cluster operations](server-operations.md#certificates).

## Connect with a client certificate

The client reads certificates in PEM format: one file, or one string, holding the
certificate and its private key.

```rust
{{#include ../../examples/src/security.rs:client_certificate}}
```

- `Certificate::from_pem` fails if the PEM doesn't hold both a certificate and a private
  key, and, as in the C# client, if the certificate isn't meant for client authentication
  (its Enhanced Key Usage must include Client Authentication, OID 1.3.6.1.5.5.7.3.2).
- With a certificate, every URL must use `https`; `initialize` rejects `http` URLs.
- `thumbprint()` returns the SHA-1 thumbprint in uppercase hex, the value the server and
  RavenDB Studio show for a certificate. `common_name()` returns the subject's CN.

RavenDB Studio and the setup wizard hand out client certificates as `.pfx` files. Convert
one to PEM with OpenSSL:

```sh
openssl pkcs12 -in admin.client.certificate.pfx -out client.pem -nodes
# OpenSSL 3 may need -legacy for files made by older tools.
```

Keep the PEM file as private as the `.pfx`: it contains the unencrypted key.

## Trust a private CA

By default the client checks the server's certificate against the operating system's
trusted roots. A server whose certificate comes from your own CA (common for internal
deployments and tests) needs that CA added:

```rust
{{#include ../../examples/src/security.rs:private_ca}}
```

The CA is trusted in addition to the system roots, only by stores using this
`Certificate`. A PEM file with several CA certificates adds all of them.

The client also checks that the server certificate was issued for the host in the URL (its
CN or a SAN entry). When it wasn't, requests fail with `Error::CertificateNameMismatch`,
whose message names the host and the names the certificate holds. A certificate from an
untrusted CA fails the TLS handshake, which surfaces as `Error::Transport` (or, for the
first request, as `Error::AllTopologyNodesDown` listing each node's error).

## When the server says no

A server that doesn't know the certificate, or doesn't grant it access to a database,
answers `403 Forbidden`. The client turns that into `Error::Authorization`. As in C#, the
message names the database, the certificate's name and its thumbprint, so you can find it
in the server's certificate list:

```rust
{{#include ../../examples/src/security.rs:check_access}}
```

`403` responses don't trigger failover: every node of the cluster shares the same
certificate configuration.

## Connections

Stores whose certificate, trusted CAs and connection settings are the same share their
HTTP connections, like the C# client's `DefaultRavenHttpClientFactory`. Creating several
stores (or executors for several databases) for one server doesn't open new TLS
connections for each.

## Compared with the C# client

| C# | Rust |
|---|---|
| `new X509Certificate2(path, password)` | `Certificate::from_pem(pem)` (PEM; convert `.pfx` with OpenSSL) |
| `store.Certificate = cert` | `DocumentStore::builder().certificate(cert)` |
| `RequestExecutor.RemoteCertificateValidationCallback` | `Certificate::with_trusted_ca(ca_pem)` |
| `AuthorizationException` | `Error::Authorization` |
| `CertificateNameMismatchException` | `Error::CertificateNameMismatch` |
| `cert.Thumbprint` | `cert.thumbprint()` |
