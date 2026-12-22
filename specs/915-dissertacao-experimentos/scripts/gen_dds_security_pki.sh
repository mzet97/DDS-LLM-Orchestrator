#!/usr/bin/env bash
# gen_dds_security_pki.sh — Gera PKI DDS Security reproduzivel (OpenSSL) para EXP9.
#
# Gera no diretorio alvo:
# - identity_ca_cert.pem / identity_ca_key.pem
# - permissions_ca_cert.pem / permissions_ca_key.pem
# - publisher_{cert,key}.pem, subscriber_{cert,key}.pem, participant_{cert,key}.pem
# - intruder_{cert,key}.pem (assinado por CA nao confiavel para teste de participante intruso)
# - governance.xml + governance.p7s (S/MIME)
# - permissions_{publisher,subscriber,intruder}.xml + .p7s
#
# Uso: ./gen_dds_security_pki.sh <OUT_DIR> [DOMAIN_ID]

set -euo pipefail

OUT_DIR="${1:-/tmp/tese-dds-sec-pki}"
DOMAIN_ID="${2:-190}"

rm -rf "$OUT_DIR"
mkdir -p "$OUT_DIR"
cd "$OUT_DIR"

# 1. Identity CA & Permissions CA
openssl ecparam -name prime256v1 -genkey -noout -out identity_ca_key.pem
openssl req -x509 -new -key identity_ca_key.pem -sha256 -days 365 \
  -subj "/C=BR/ST=RJ/O=UERJ-Tese/CN=DDS-Identity-CA" -out identity_ca_cert.pem

openssl ecparam -name prime256v1 -genkey -noout -out permissions_ca_key.pem
openssl req -x509 -new -key permissions_ca_key.pem -sha256 -days 365 \
  -subj "/C=BR/ST=RJ/O=UERJ-Tese/CN=DDS-Permissions-CA" -out permissions_ca_cert.pem

# Rogue CA para o participante intruso (nao confiavel)
openssl ecparam -name prime256v1 -genkey -noout -out rogue_ca_key.pem
openssl req -x509 -new -key rogue_ca_key.pem -sha256 -days 365 \
  -subj "/C=BR/ST=RJ/O=Rogue/CN=Rogue-CA" -out rogue_ca_cert.pem

gen_leaf() {
  local name="$1" cn="$2" ca_cert="$3" ca_key="$4"
  openssl ecparam -name prime256v1 -genkey -noout -out "${name}_key.pem"
  openssl req -new -key "${name}_key.pem" -subj "/C=BR/ST=RJ/O=UERJ-Tese/CN=${cn}" -out "${name}.csr"
  openssl x509 -req -in "${name}.csr" -CA "$ca_cert" -CAkey "$ca_key" -CAcreateserial \
    -out "${name}_cert.pem" -days 365 -sha256 >/dev/null 2>&1
  rm -f "${name}.csr"
}

gen_leaf "publisher" "dds-publisher" identity_ca_cert.pem identity_ca_key.pem
gen_leaf "subscriber" "dds-subscriber" identity_ca_cert.pem identity_ca_key.pem
gen_leaf "participant" "dds-participant" identity_ca_cert.pem identity_ca_key.pem
gen_leaf "intruder" "dds-intruder" rogue_ca_cert.pem rogue_ca_key.pem

# 2. Governance XML (autenticacao obrigatoria + criptografia de payload no dominio)
cat > governance.xml <<EOF
<?xml version="1.0" encoding="utf-8"?>
<dds xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance"
     xsi:noNamespaceSchemaLocation="http://www.omg.org/spec/DDS-SECURITY/20170901/omg_shared_ca_governance.xsd">
  <domain_access_rules>
    <domain_rule>
      <domains>
        <id>${DOMAIN_ID}</id>
      </domains>
      <allow_unauthenticated_participants>false</allow_unauthenticated_participants>
      <enable_join_access_control>true</enable_join_access_control>
      <discovery_protection_kind>NONE</discovery_protection_kind>
      <liveliness_protection_kind>NONE</liveliness_protection_kind>
      <rtps_protection_kind>NONE</rtps_protection_kind>
      <topic_access_rules>
        <topic_rule>
          <topic_expression>*</topic_expression>
          <enable_discovery_protection>false</enable_discovery_protection>
          <enable_liveliness_protection>false</enable_liveliness_protection>
          <enable_read_access_control>true</enable_read_access_control>
          <enable_write_access_control>true</enable_write_access_control>
          <metadata_protection_kind>NONE</metadata_protection_kind>
          <data_protection_kind>ENCRYPT</data_protection_kind>
        </topic_rule>
      </topic_access_rules>
    </domain_rule>
  </domain_access_rules>
</dds>
EOF

sign_xml() {
  local in_xml="$1" out_p7s="$2"
  openssl smime -sign -in "$in_xml" -text -out "$out_p7s" \
    -signer permissions_ca_cert.pem -inkey permissions_ca_key.pem
}

sign_xml governance.xml governance.p7s

write_perm() {
  local role="$1" cn="$2"
  cat > "permissions_${role}.xml" <<EOF
<?xml version="1.0" encoding="utf-8"?>
<dds xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance"
     xsi:noNamespaceSchemaLocation="http://www.omg.org/spec/DDS-SECURITY/20170901/omg_shared_ca_permissions.xsd">
  <permissions>
    <grant name="${role}_grant">
      <subject_name>CN=${cn},O=UERJ-Tese,ST=RJ,C=BR</subject_name>
      <validity>
        <not_before>2025-01-01T00:00:00</not_before>
        <not_after>2030-01-01T00:00:00</not_after>
      </validity>
      <allow_rule>
        <domains><id>${DOMAIN_ID}</id></domains>
        <publish><topics><topic>*</topic></topics></publish>
        <subscribe><topics><topic>*</topic></topics></subscribe>
      </allow_rule>
      <default>DENY</default>
    </grant>
  </permissions>
</dds>
EOF
  sign_xml "permissions_${role}.xml" "permissions_${role}.p7s"
}

write_perm "publisher" "dds-publisher"
write_perm "subscriber" "dds-subscriber"
write_perm "intruder" "dds-intruder"
cp permissions_publisher.xml permissions.xml
cp permissions_publisher.p7s permissions.p7s

echo "PKI DDS Security gerada em ${OUT_DIR} (domain=${DOMAIN_ID})"
