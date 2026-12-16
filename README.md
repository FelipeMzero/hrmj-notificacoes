# Sistema de Notificações Corporativas (HRMJ / IMS)

Sistema desenvolvido em **Rust** com interface nativa (`eframe`/`egui`), tipografia **Outfit** e integração direta com o **Active Directory** (`HRMJSER004.hrmj.pa.org` / `DC=hrmj,DC=pa,DC=org`).

## Estrutura do Projeto

- `crates/shared`: Modelos compartilhados (notificações, recorrência, OUs, estações, WebSocket) e tema visual (fonte Outfit + logos [hrmj.png](logo/hrmj.png) e [ims.png](logo/ims.png)).
- `crates/admin-server`: Servidor HTTP/WebSocket (`axum`), integração LDAP com Active Directory (`ldap3`), banco local SQLite (`rusqlite`) e motor de agendamento.
- `crates/admin-panel`: Aplicação desktop nativa da **Estação Principal (Admin)**.
- `crates/client-agent`: Agente leve para as **Estações Clientes**, com ícone na bandeja do Windows e exibição de notificações em **Popup** sempre visível.

## Configuração

1. **Estação Principal (`config.toml`)**:
   - Configure endereço de escuta (`listen_addr`), caminho do banco SQLite (`database_path`) e credenciais LDAP do AD (`config.example.toml` serve como modelo).
2. **Estação Cliente (`client-config.toml`)**:
   - Aponte `server_url` para o IP/hostname da Estação Principal (ex.: `ws://10.0.0.10:8080/ws`).

## Como Executar

- **Estação Principal (Admin)**:
  Execute `admin-panel.exe` na pasta onde está o `config.toml` (ou passe o caminho como argumento: `admin-panel.exe C:\caminho\config.toml`).
- **Estação Cliente**:
  Execute `client-agent.exe` na pasta onde está o `client-config.toml` (ou passe o caminho como argumento). O agente ficará na bandeja do sistema e abrirá o popup automaticamente ao receber avisos.

## Como Compilar e Testar

```powershell
cargo test --workspace
cargo build --release --workspace
```
