import io

ROOT = 'D:/pojia/pi-desktop-next/'

def load(name):
    with io.open(ROOT + name, 'r', encoding='utf-8', newline='') as f:
        raw = f.read()
    return raw.replace('\r\n', '\n'), '\r\n' in raw

def save(name, text, crlf):
    if crlf:
        text = text.replace('\n', '\r\n')
    with io.open(ROOT + name, 'w', encoding='utf-8', newline='') as f:
        f.write(text)

def sub(text, old, new, label):
    assert text.count(old) == 1, 'anchor %s: %d hits' % (label, text.count(old))
    return text.replace(old, new)

# ------------------------------------------------------------- app.rs
t, crlf = load('src/app.rs')

# 1. the sidebar list must include every open workspace, even the empty ones.
t = sub(t, """    fn refresh_sessions(&mut self, cx: &mut Context<Self>) {
        let rt = self.tokio_rt.clone();""",
        """    fn refresh_sessions(&mut self, cx: &mut Context<Self>) {
        // The groups come from `*.jsonl` files on disk, so a folder the user
        // just opened has no group at all until pi writes its first session --
        // the click looked like it did nothing. The open tabs are the list of
        // workspaces that must be visible before any of that exists.
        let open: Vec<(String, String)> = self
            .tabs
            .iter()
            .map(|tab| {
                (
                    tab.cwd.to_string_lossy().to_string(),
                    store::project_name_for(&tab.cwd),
                )
            })
            .collect();
        let rt = self.tokio_rt.clone();""", 'refresh_sessions capture')

t = sub(t, """            if let Ok(groups) = rx.await {
                let _ = this.update(cx, |app, cx| {
                    app.project_groups = groups;
                    cx.notify();
                });
            }""",
        """            if let Ok(groups) = rx.await {
                let _ = this.update(cx, |app, cx| {
                    app.project_groups = with_open_workspaces(groups, &open);
                    cx.notify();
                });
            }""", 'refresh_sessions apply')

# 2. free function next to the other tab helpers
t = sub(t, """/// The same folder spelled two ways:""",
        """/// Add a group for every open workspace the disk scan did not find.
///
/// A group with no sessions is the normal state of a folder somebody just
/// opened; leaving it out of the sidebar is what makes the project picker look
/// like it silently failed.
fn with_open_workspaces(groups: Vec<ProjectGroup>, open: &[(String, String)]) -> Vec<ProjectGroup> {
    let mut missing: Vec<ProjectGroup> = Vec::new();
    for (cwd, name) in open {
        if cwd.is_empty() {
            continue;
        }
        let path = Path::new(cwd);
        let known = groups
            .iter()
            .chain(missing.iter())
            .any(|group| same_folder(Path::new(&group.cwd), path));
        if known {
            continue;
        }
        missing.push(ProjectGroup {
            cwd: cwd.clone(),
            project_name: name.clone(),
            encoded_dir: store::encode_cwd(path),
            sessions: Vec::new(),
            last_modified_ms: 0,
        });
    }
    // First: the folder on screen is the one the user is asking about.
    missing.into_iter().chain(groups).collect()
}

/// The same folder spelled two ways:""", 'with_open_workspaces fn')

# 3. one close-tab path, so reaping a draft also sends the extension cancel and
#    kills the child instead of leaking it.
t = sub(t, """            TitlebarAction::CloseTab(id) => {
                if self.tabs.len() <= 1 {
                    return;
                }
                if let Some(pos) = self.tabs.iter().position(|t| t.id == id) {
                    let removed = self.tabs.remove(pos);
                    // The dialog goes away with the tab; the extension that
                    // asked must not be left waiting for an answer that can
                    // never arrive.
                    if let (Some(dialog), Some(client)) =
                        (&removed.active_extension_dialog, &removed.client)
                    {
                        let resp = ExtensionUiResponse::cancel(dialog.request_id().to_string());
                        let client = client.clone();
                        self.tokio_rt.spawn(async move {
                            let _ = client.send_extension_ui_response(resp).await;
                        });
                    }
                    if let Some(client) = removed.client {
                        self.tokio_rt.spawn(async move {
                            let _ = client.shutdown().await;
                        });
                    }
                    if self.active_tab_id == id {
                        let next_idx = pos.min(self.tabs.len() - 1);
                        self.active_tab_id = self.tabs[next_idx].id.clone();
                        // Same reason as `SelectTab`: the tree belongs to the
                        // session, and closing a tab switches to another one.
                        if self.inspector_tab == InspectorTab::Tree {
                            self.refresh_tree(cx);
                        }
                    }
                    cx.notify();
                }
            }""",
        """            TitlebarAction::CloseTab(id) => {
                self.close_tab(&id, cx);
                self.refresh_sessions(cx);
            }""", 'close tab arm')

t = sub(t, """    /// Open a brand-new live session tab in `cwd`.""",
        """    /// Drop a tab, its extension dialog and its child process. The last tab
    /// stays: a window with no session has no composer to type in.
    fn close_tab(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.tabs.len() <= 1 {
            return;
        }
        let Some(pos) = self.tabs.iter().position(|tab| tab.id == id) else {
            return;
        };
        let removed = self.tabs.remove(pos);
        // The dialog goes away with the tab; the extension that asked must not
        // be left waiting for an answer that can never arrive.
        if let (Some(dialog), Some(client)) = (&removed.active_extension_dialog, &removed.client) {
            let resp = ExtensionUiResponse::cancel(dialog.request_id().to_string());
            let client = client.clone();
            self.tokio_rt.spawn(async move {
                let _ = client.send_extension_ui_response(resp).await;
            });
        }
        if let Some(client) = removed.client {
            self.tokio_rt.spawn(async move {
                let _ = client.shutdown().await;
            });
        }
        if self.active_tab_id == id {
            let next_idx = pos.min(self.tabs.len() - 1);
            self.active_tab_id = self.tabs[next_idx].id.clone();
            // Same reason as `SelectTab`: the tree belongs to the session, and
            // closing a tab switches to another one.
            if self.inspector_tab == InspectorTab::Tree {
                self.refresh_tree(cx);
            }
        }
        cx.notify();
    }

    /// Open a brand-new live session tab in `cwd`.""", 'close_tab fn')

# 4. reaping: a new tab in another folder retires the untouched draft you left
t = sub(t, """        let tab = TabSession::new_draft(cwd, &self.default_model_label, self.default_thinking);
        let id = tab.id.clone();
        self.tabs.push(tab);
        self.active_tab_id = id.clone();
        self.connect_tab_rpc(id.clone(), cx);
        self.refresh_tab_workspace(id, cx);
        self.focus_composer(window, cx);
        cx.notify();
    }""",
        """        let tab = TabSession::new_draft(cwd.clone(), &self.default_model_label, self.default_thinking);
        let id = tab.id.clone();
        self.tabs.push(tab);
        self.active_tab_id = id.clone();
        self.connect_tab_rpc(id.clone(), cx);
        self.refresh_tab_workspace(id, cx);
        self.focus_composer(window, cx);
        // Opening a workspace means leaving the one you were in. An untouched
        // draft somewhere else is not a tab, it is the empty state of a folder
        // nobody is working in any more -- and two identical 新建会话 tabs is
        // what made "opened a project" look like "opened a project twice".
        let left_behind: Vec<String> = self
            .tabs
            .iter()
            .filter(|tab| tab.is_blank_draft() && !same_folder(&tab.cwd, &cwd))
            .map(|tab| tab.id.clone())
            .collect();
        for stale in left_behind {
            self.close_tab(&stale, cx);
        }
        self.refresh_sessions(cx);
        cx.notify();
    }""", 'reap drafts')

# 5. the picker and the palette both go through the same path as the sidebar +
t = sub(t, """        // Trust banner, MCP servers and plugins all read the *active* tab's
        // cwd, so they are loaded for the new folder, not the old one.
        self.reload_mcp_servers(&dir);
        self.reload_plugins(&dir);
        self.refresh_sessions(cx);
        self.open_new_tab(dir, window, cx);
        self.refresh_project_trust();
    }""",
        """        self.open_new_session_in_folder(dir.to_string_lossy().to_string(), window, cx);
    }""", 'open_project delegate')

t = sub(t, """            CommandPaletteAction::OpenWorkspace(cwd) => {
                let path = PathBuf::from(&cwd);
                self.open_new_tab(path, window, cx);
                self.show_toast(format!("已在新工作区开启会话：{}", cwd), false, cx);
            }""",
        """            CommandPaletteAction::OpenWorkspace(cwd) => {
                // Same path as the sidebar picker: a workspace that already has
                // a tab is switched to, not opened a second time.
                let before = self.tabs.len();
                self.open_project(PathBuf::from(&cwd), window, cx);
                if self.tabs.len() > before {
                    self.show_toast(format!("已在新工作区开启会话：{}", cwd), false, cx);
                }
            }""", 'palette workspace arm')

# 6. the new project's session file arrives with the handshake: re-scan then
t = sub(t, """                        if let Some(tab) = app.tab_by_id_mut(&tab_id_init) {
                            tab.client = Some(client);""",
        """                        // pi creates the session file during the handshake, and
                        // that is the moment a folder becomes a sidebar group.
                        let mut new_session_file = false;
                        if let Some(tab) = app.tab_by_id_mut(&tab_id_init) {
                            tab.client = Some(client);""", 'flag capture')

t = sub(t, """                                if let Some(path) = st.session_file {
                                    if !path.is_empty() {
                                        tab.session_path = Some(PathBuf::from(path));
                                    }
                                }""",
        """                                if let Some(path) = st.session_file {
                                    if !path.is_empty() {
                                        new_session_file = new_session_file
                                            || tab.session_path.is_none();
                                        tab.session_path = Some(PathBuf::from(path));
                                    }
                                }""", 'session file arrival')

t = sub(t, """                        app.sync_session_rift(&tab_id_init, cx);""",
        """                        app.sync_session_rift(&tab_id_init, cx);
                        // pi writes the session file during the handshake, which is
                        // the moment the folder becomes a group in the sidebar.
                        if new_session_file {
                            app.refresh_sessions(cx);
                        }""", 'refresh after handshake')
save('src/app.rs', t, crlf)
print('patched store.rs / sidebar.rs / app.rs')
