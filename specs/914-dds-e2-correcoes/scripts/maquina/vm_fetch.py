#!/usr/bin/env python3
"""Copia arquivos DE uma VM para um diretorio local (so leitura na VM).

Credenciais pelas variaveis de ambiente VM_USER e VM_PW (transientes).
NUNCA imprime usuario/senha.

Uso: VM_USER=... VM_PW=... python vm_fetch.py <host> <dir local> <remoto> [<remoto>...]

Cada <remoto> pode ser um arquivo ou um diretorio (este ultimo e copiado em
profundidade). Arquivos maiores que MAX_BYTES sao pulados com aviso.
"""
import os
import stat
import sys

import paramiko

MAX_BYTES = 8 * 1024 * 1024


def main():
    if len(sys.argv) < 4:
        raise SystemExit(__doc__)
    user = os.environ.get("VM_USER")
    pw = os.environ.get("VM_PW")
    if not user or not pw:
        raise SystemExit("credenciais ausentes: defina VM_USER e VM_PW")
    host, local_dir = sys.argv[1], sys.argv[2]
    remotes = sys.argv[3:]
    os.makedirs(local_dir, exist_ok=True)
    transport = paramiko.Transport((host, 22))
    transport.connect(username=user, password=pw)
    got, skipped = [], []

    def pull(sftp, remote, local):
        st = sftp.stat(remote)
        if stat.S_ISDIR(st.st_mode):
            os.makedirs(local, exist_ok=True)
            for name in sorted(sftp.listdir(remote)):
                pull(sftp, remote + "/" + name, os.path.join(local, name))
        else:
            if st.st_size > MAX_BYTES:
                skipped.append("%s (%d B)" % (remote, st.st_size))
                return
            sftp.get(remote, local)
            got.append(remote)

    try:
        sftp = paramiko.SFTPClient.from_transport(transport)
        for remote in remotes:
            name = os.path.basename(remote.rstrip("/"))
            pull(sftp, remote, os.path.join(local_dir, name))
        sftp.close()
    finally:
        transport.close()
    print("%s: copiados %d arquivos para %s" % (host, len(got), local_dir))
    for path in skipped:
        print("  pulado (grande): " + path)


if __name__ == "__main__":
    main()
