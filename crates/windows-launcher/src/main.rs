#![cfg_attr(not(target_os = "windows"), allow(dead_code, unused_imports))]

mod personal_qq;

use base64::{
    engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD},
    Engine,
};
use rand::{rngs::OsRng, RngCore};
use serde::{Deserialize, Serialize};
use std::{
    env,
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    net::{TcpListener, TcpStream},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    thread,
    time::{Duration, Instant},
};

use personal_qq::PersonalQqConfig;

const PORTABLE_CONFIG_SCHEMA_VERSION: u32 = 2;
const PERSONAL_QQ_UPDATE_VALIDATION_PERIOD: Duration = Duration::from_secs(20);

#[derive(Debug, Clone, PartialEq, Eq)]
struct PendingPersonalQqUpdate {
    previous_version: String,
    candidate_version: String,
    started_at: Instant,
}

impl PendingPersonalQqUpdate {
    fn new(previous_version: &str, candidate_version: &str, started_at: Instant) -> Option<Self> {
        (previous_version != candidate_version).then(|| Self {
            previous_version: previous_version.to_owned(),
            candidate_version: candidate_version.to_owned(),
            started_at,
        })
    }

    fn validation_complete(&self, now: Instant) -> bool {
        now.duration_since(self.started_at) >= PERSONAL_QQ_UPDATE_VALIDATION_PERIOD
    }
}

fn legacy_config_schema_version() -> u32 {
    1
}

#[derive(Debug, Serialize, Deserialize)]
struct PortableConfig {
    #[serde(default = "legacy_config_schema_version")]
    schema_version: u32,
    database_password: String,
    session_secret: String,
    master_key: String,
    onebot_token: String,
    web_port: u16,
    postgres_port: u16,
    #[serde(default)]
    personal_qq: PersonalQqConfig,
}

fn main() {
    if let Err(error) = run() {
        eprintln!("Dice Keeper failed to start: {error}");
        eprintln!("Press Enter to close.");
        let _ = io::stdin().read_line(&mut String::new());
        std::process::exit(1);
    }
}

fn run() -> Result<(), String> {
    #[cfg(not(target_os = "windows"))]
    return Err("the portable launcher only runs on Windows".into());

    #[cfg(target_os = "windows")]
    {
        let root = env::current_exe()
            .map_err(display)?
            .parent()
            .ok_or_else(|| "cannot find the portable directory".to_owned())?
            .to_path_buf();
        let root = portable_runtime_path(root);
        let data_dir = root.join("data");
        fs::create_dir_all(&data_dir).map_err(display)?;
        let mut config = load_or_create_config(&data_dir)?;

        let _instance_lock = match acquire_instance_lock(&data_dir) {
            Ok(lock) => lock,
            Err(error) if error.raw_os_error() == Some(32) => {
                let url = format!("http://127.0.0.1:{}", config.web_port);
                if http_ready(config.web_port) {
                    println!("Dice Keeper is already running: {url}");
                    open_browser(&url);
                    return Ok(());
                }
                return Err(
                    "another DiceKeeper.exe is starting from this folder; wait and try again"
                        .into(),
                );
            }
            Err(error) => return Err(format!("cannot lock the portable data folder: {error}")),
        };

        config.web_port = choose_port(config.web_port, 8080..=8099)?;
        if !postgres_is_running(&root, &data_dir)? {
            config.postgres_port = choose_port(config.postgres_port, 55432..=55462)?;
        }
        save_config(&data_dir, &config)?;

        let mut runtime = PortableRuntime::new(&root, &data_dir)?;
        match start_or_attach_postgres(&root, &data_dir, &config)? {
            PostgresProcess::Started(child) => runtime.attach_postgres(child)?,
            PostgresProcess::Existing => runtime.manage_existing_postgres(),
        }
        wait_for_postgres(
            &root,
            &config,
            runtime.postgres.as_mut(),
            Duration::from_secs(60),
        )?;

        let server = start_server(&root, &data_dir, &config)?;
        runtime.attach_server(server)?;
        wait_for_http(
            config.web_port,
            runtime.server.as_mut(),
            Duration::from_secs(90),
        )?;

        let url = format!("http://127.0.0.1:{}", config.web_port);
        println!("Dice Keeper is ready: {url}");
        if env::var_os("DICE_PORTABLE_NO_BROWSER").is_none() {
            open_browser(&url);
        }

        if !env::args().any(|argument| argument == "--smoke-test") {
            println!("Keep this window open. Press Enter to stop Dice Keeper safely.");
            supervise_personal_qq_until_shutdown(&mut runtime, &data_dir, &mut config)?;
        }

        runtime.shutdown()?;
        println!("Dice Keeper stopped. The data folder is safe to move.");
        Ok(())
    }
}

fn load_or_create_config(data_dir: &Path) -> Result<PortableConfig, String> {
    let path = data_dir.join("portable-config.json");
    let backup = data_dir.join("portable-config.backup.json");
    let temporary = data_dir.join("portable-config.new.json");

    match read_config(&path) {
        Ok(Some(config)) => return Ok(config),
        Ok(None) => {}
        Err(primary_error) => {
            if let Some(config) = read_config(&backup)? {
                fs::copy(&backup, &path).map_err(display)?;
                eprintln!("Recovered portable-config.json from its backup after: {primary_error}");
                return Ok(config);
            }
            if let Some(config) = read_config(&temporary)? {
                fs::rename(&temporary, &path).map_err(display)?;
                eprintln!(
                    "Recovered portable-config.json from an interrupted save after: {primary_error}"
                );
                return Ok(config);
            }
            return Err(format!(
                "portable-config.json is invalid and no valid backup exists: {primary_error}"
            ));
        }
    }

    if let Some(config) = read_config(&backup)? {
        fs::copy(&backup, &path).map_err(display)?;
        return Ok(config);
    }
    if let Some(config) = read_config(&temporary)? {
        fs::rename(&temporary, &path).map_err(display)?;
        return Ok(config);
    }

    Ok(PortableConfig {
        schema_version: PORTABLE_CONFIG_SCHEMA_VERSION,
        database_password: random_urlsafe(32),
        session_secret: random_urlsafe(48),
        master_key: random_standard(32),
        onebot_token: random_urlsafe(32),
        web_port: 8080,
        postgres_port: 55432,
        personal_qq: PersonalQqConfig::default(),
    })
}

fn read_config(path: &Path) -> Result<Option<PortableConfig>, String> {
    if !path.exists() {
        return Ok(None);
    }
    let mut content = String::new();
    File::open(path)
        .map_err(display)?
        .read_to_string(&mut content)
        .map_err(display)?;
    let mut config: PortableConfig = serde_json::from_str(&content).map_err(display)?;
    migrate_config(&mut config)?;
    Ok(Some(config))
}

fn migrate_config(config: &mut PortableConfig) -> Result<(), String> {
    if config.schema_version == 0 || config.schema_version > PORTABLE_CONFIG_SCHEMA_VERSION {
        return Err(format!(
            "unsupported portable config schema version {}",
            config.schema_version
        ));
    }
    if config.schema_version < PORTABLE_CONFIG_SCHEMA_VERSION {
        config.schema_version = PORTABLE_CONFIG_SCHEMA_VERSION;
    }
    if config.personal_qq.component_version.is_empty() {
        config.personal_qq.component_version = personal_qq::COMPONENT_VERSION.to_owned();
    }
    Ok(())
}

fn save_config(data_dir: &Path, config: &PortableConfig) -> Result<(), String> {
    let path = data_dir.join("portable-config.json");
    let backup = data_dir.join("portable-config.backup.json");
    let temporary = data_dir.join("portable-config.new.json");
    let content = serde_json::to_vec_pretty(config).map_err(display)?;

    let mut file = OpenOptions::new()
        .create(true)
        .truncate(true)
        .write(true)
        .open(&temporary)
        .map_err(display)?;
    file.write_all(&content).map_err(display)?;
    file.sync_all().map_err(display)?;
    drop(file);

    if path.exists() {
        if backup.exists() {
            fs::remove_file(&backup).map_err(display)?;
        }
        fs::rename(&path, &backup).map_err(display)?;
    }
    if let Err(error) = fs::rename(&temporary, &path) {
        if !path.exists() && backup.exists() {
            let _ = fs::rename(&backup, &path);
        }
        return Err(display(error));
    }
    Ok(())
}

fn random_urlsafe(length: usize) -> String {
    let mut bytes = vec![0_u8; length];
    OsRng.fill_bytes(&mut bytes);
    URL_SAFE_NO_PAD.encode(bytes)
}

fn random_standard(length: usize) -> String {
    let mut bytes = vec![0_u8; length];
    OsRng.fill_bytes(&mut bytes);
    STANDARD.encode(bytes)
}

fn choose_port(current: u16, fallback: std::ops::RangeInclusive<u16>) -> Result<u16, String> {
    if TcpListener::bind(("127.0.0.1", current)).is_ok() {
        return Ok(current);
    }
    fallback
        .into_iter()
        .find(|port| TcpListener::bind(("127.0.0.1", *port)).is_ok())
        .ok_or_else(|| "no local port is available".to_owned())
}

// PostgreSQL tools may use the system ANSI code page for command-line paths.
// Use the same directory's ASCII alias when one is available on this volume.
#[cfg(target_os = "windows")]
fn portable_runtime_path(root: PathBuf) -> PathBuf {
    use std::ffi::OsString;
    use std::os::windows::ffi::{OsStrExt, OsStringExt};
    use windows_sys::Win32::Storage::FileSystem::GetShortPathNameW;

    if root.as_os_str().as_encoded_bytes().is_ascii() {
        return root;
    }
    let path: Vec<u16> = root.as_os_str().encode_wide().chain([0]).collect();
    let mut short = vec![0u16; 32768];
    // SAFETY: path is NUL-terminated, and the separate writable buffer has
    // exactly the capacity in UTF-16 code units supplied to the API.
    let len = unsafe { GetShortPathNameW(path.as_ptr(), short.as_mut_ptr(), short.len() as u32) }
        as usize;
    if len > 0 && len < short.len() && short[..len].iter().all(|ch| *ch < 128) {
        return PathBuf::from(OsString::from_wide(&short[..len]));
    }
    root
}

#[cfg(target_os = "windows")]
fn acquire_instance_lock(data_dir: &Path) -> io::Result<File> {
    use std::os::windows::fs::OpenOptionsExt;

    OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .share_mode(0)
        .open(data_dir.join("portable.lock"))
}

fn postgres_paths(root: &Path) -> (PathBuf, PathBuf, PathBuf, PathBuf) {
    let bin = root.join("runtime").join("postgresql").join("bin");
    (
        bin.join("initdb.exe"),
        bin.join("pg_ctl.exe"),
        bin.join("pg_isready.exe"),
        bin.join("postgres.exe"),
    )
}

fn validate_postgres_runtime(root: &Path) -> Result<(), String> {
    let (initdb, pg_ctl, pg_isready, postgres) = postgres_paths(root);
    for path in [initdb, pg_ctl, pg_isready, postgres] {
        if !path.exists() {
            return Err(format!(
                "portable PostgreSQL runtime is missing {}",
                path.file_name()
                    .and_then(|name| name.to_str())
                    .unwrap_or("a required executable")
            ));
        }
    }
    Ok(())
}

fn postgres_is_running(root: &Path, data_dir: &Path) -> Result<bool, String> {
    let database_dir = data_dir.join("postgresql");
    if !database_dir.join("PG_VERSION").exists() {
        return Ok(false);
    }
    validate_postgres_runtime(root)?;
    let (_, pg_ctl, _, _) = postgres_paths(root);
    let status = Command::new(pg_ctl)
        .arg("status")
        .arg("-D")
        .arg(database_dir)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map_err(display)?;
    Ok(status.success())
}

enum PostgresProcess {
    Started(Child),
    Existing,
}

fn start_or_attach_postgres(
    root: &Path,
    data_dir: &Path,
    config: &PortableConfig,
) -> Result<PostgresProcess, String> {
    validate_postgres_runtime(root)?;
    let (initdb, _, _, postgres) = postgres_paths(root);
    let database_dir = data_dir.join("postgresql");

    if postgres_is_running(root, data_dir)? {
        return Ok(PostgresProcess::Existing);
    }

    if !database_dir.join("PG_VERSION").exists() {
        fs::create_dir_all(&database_dir).map_err(display)?;
        let password_file = data_dir.join(".postgres-password");
        fs::write(&password_file, &config.database_password).map_err(display)?;
        let status_result = Command::new(&initdb)
            .arg("-D")
            .arg(&database_dir)
            .arg("-U")
            .arg("dice")
            .arg("--pwfile")
            .arg(&password_file)
            .arg("--encoding=UTF8")
            .arg("--no-locale")
            .arg("--auth-host=scram-sha-256")
            .status();
        let _ = fs::remove_file(&password_file);
        let status = status_result.map_err(display)?;
        if !status.success() {
            return Err("portable PostgreSQL initialization failed".into());
        }
    }

    let log = OpenOptions::new()
        .create(true)
        .append(true)
        .open(data_dir.join("postgresql.log"))
        .map_err(display)?;
    let error_log = log.try_clone().map_err(display)?;
    let child = Command::new(postgres)
        .arg("-D")
        .arg(&database_dir)
        .arg("-p")
        .arg(config.postgres_port.to_string())
        .arg("-h")
        .arg("127.0.0.1")
        .stdout(Stdio::from(log))
        .stderr(Stdio::from(error_log))
        .spawn()
        .map_err(display)?;
    Ok(PostgresProcess::Started(child))
}

fn wait_for_postgres(
    root: &Path,
    config: &PortableConfig,
    mut child: Option<&mut Child>,
    timeout: Duration,
) -> Result<(), String> {
    let (_, _, pg_isready, _) = postgres_paths(root);
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        let ready = Command::new(&pg_isready)
            .arg("-q")
            .arg("-h")
            .arg("127.0.0.1")
            .arg("-p")
            .arg(config.postgres_port.to_string())
            .arg("-U")
            .arg("dice")
            .arg("-d")
            .arg("postgres")
            .status()
            .is_ok_and(|status| status.success());
        if ready {
            return Ok(());
        }
        if let Some(process) = child.as_deref_mut() {
            if let Some(status) = process.try_wait().map_err(display)? {
                return Err(format!(
                    "portable PostgreSQL exited during startup with {status}; inspect data/postgresql.log"
                ));
            }
        }
        thread::sleep(Duration::from_millis(500));
    }
    Err("portable PostgreSQL did not become ready; inspect data/postgresql.log".into())
}

fn start_server(root: &Path, data_dir: &Path, config: &PortableConfig) -> Result<Child, String> {
    let executable = root.join("dice-server.exe");
    if !executable.exists() {
        return Err("dice-server.exe is missing from the portable directory".into());
    }
    let static_dir = root.join("web");
    if !static_dir.join("index.html").exists() {
        return Err("web/index.html is missing from the portable directory".into());
    }
    let log = OpenOptions::new()
        .create(true)
        .append(true)
        .open(data_dir.join("dice-server.log"))
        .map_err(display)?;
    let error_log = log.try_clone().map_err(display)?;
    let database_url = format!(
        "postgres://dice:{}@127.0.0.1:{}/postgres",
        config.database_password, config.postgres_port
    );
    Command::new(executable)
        .current_dir(root)
        .env("DATABASE_URL", database_url)
        .env("DICE_BIND", format!("127.0.0.1:{}", config.web_port))
        .env(
            "DICE_PUBLIC_URL",
            format!("http://127.0.0.1:{}", config.web_port),
        )
        .env("DICE_STATIC_DIR", static_dir)
        .env("DICE_SESSION_SECRET", &config.session_secret)
        .env("DICE_MASTER_KEY", &config.master_key)
        .env("ONEBOT_ACCESS_TOKEN", &config.onebot_token)
        .env(
            "DICE_PORTABLE_CONTROL_DIR",
            personal_qq::control_dir(data_dir),
        )
        .env(
            "DICE_PERSONAL_QQ_QRCODE_PATH",
            personal_qq::qrcode_path(data_dir),
        )
        .env("RUST_LOG", "info,dice_server=debug")
        .stdout(Stdio::from(log))
        .stderr(Stdio::from(error_log))
        .spawn()
        .map_err(display)
}

fn wait_for_http(
    port: u16,
    mut child: Option<&mut Child>,
    timeout: Duration,
) -> Result<(), String> {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if http_ready(port) {
            return Ok(());
        }
        if let Some(process) = child.as_deref_mut() {
            if let Some(status) = process.try_wait().map_err(display)? {
                return Err(format!(
                    "the web service exited during startup with {status}; inspect data/dice-server.log"
                ));
            }
        }
        thread::sleep(Duration::from_millis(500));
    }
    Err("the web service did not become ready; inspect data/dice-server.log".into())
}

fn http_ready(port: u16) -> bool {
    let Ok(mut stream) = TcpStream::connect_timeout(
        &format!("127.0.0.1:{port}")
            .parse()
            .expect("valid socket address"),
        Duration::from_millis(250),
    ) else {
        return false;
    };
    let _ = stream.set_read_timeout(Some(Duration::from_millis(500)));
    let _ = stream.write_all(
        b"GET /api/v1/health/ready HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n",
    );
    let mut response = [0_u8; 128];
    stream
        .read(&mut response)
        .is_ok_and(|size| String::from_utf8_lossy(&response[..size]).contains(" 200 "))
}

#[cfg(target_os = "windows")]
fn supervise_personal_qq_until_shutdown(
    runtime: &mut PortableRuntime,
    data_dir: &Path,
    config: &mut PortableConfig,
) -> Result<(), String> {
    use std::sync::mpsc::{self, TryRecvError};

    let control_dir = personal_qq::control_dir(data_dir);
    fs::create_dir_all(&control_dir).map_err(display)?;
    if !config.personal_qq.enabled && !personal_qq::request_pending(&control_dir) {
        personal_qq::write_status(&control_dir, "idle", "尚未启用个人 QQ")?;
    }

    let (shutdown_tx, shutdown_rx) = mpsc::channel();
    thread::spawn(move || {
        let _ = io::stdin().read_line(&mut String::new());
        let _ = shutdown_tx.send(());
    });

    let mut attempted = false;
    let mut pending_update: Option<PendingPersonalQqUpdate> = None;
    let mut rollback_version: Option<String> = None;
    loop {
        match shutdown_rx.try_recv() {
            Ok(()) | Err(TryRecvError::Disconnected) => break,
            Err(TryRecvError::Empty) => {}
        }

        if let Some(status) = runtime.poll_connector()? {
            if let Some(update) = pending_update.take() {
                personal_qq::write_status(
                    &control_dir,
                    "rolling_back",
                    &format!(
                        "NapCat {} 在启动验证期内退出（{status}），正在回退到 {}",
                        update.candidate_version, update.previous_version
                    ),
                )?;
                rollback_version = Some(update.previous_version);
                attempted = false;
            } else {
                personal_qq::write_status(
                    &control_dir,
                    "failed",
                    &format!(
                        "个人 QQ 组件已退出（{status}）；请确认已安装最新版官方 QQ 后在网页重试"
                    ),
                )?;
                attempted = true;
            }
        }

        let request_action = if personal_qq::request_pending(&control_dir) {
            match personal_qq::read_request_action(&control_dir) {
                Ok(action) => Some(action),
                Err(_) => {
                    personal_qq::write_status(
                        &control_dir,
                        "failed",
                        "个人 QQ 启动请求无效、动作不受支持或缺少风险确认",
                    )?;
                    personal_qq::consume_request(&control_dir)?;
                    attempted = true;
                    None
                }
            }
        } else {
            None
        };
        let requested = request_action.is_some();
        if requested && runtime.connector_is_running() {
            let (state, message) = match request_action {
                Some(personal_qq::PersonalQqRequestAction::Switch) => (
                    "switching_account",
                    "正在停止旧的个人 QQ 组件、清除自动登录账号并生成新的登录二维码",
                ),
                _ => ("restarting", "正在停止旧的个人 QQ 组件并重新启动"),
            };
            personal_qq::write_status(&control_dir, state, message)?;
            runtime.stop_connector()?;
            pending_update = None;
            rollback_version = None;
            attempted = false;
        } else if requested {
            attempted = false;
        }

        if runtime.connector_is_running()
            && pending_update
                .as_ref()
                .is_some_and(|update| update.validation_complete(Instant::now()))
        {
            let update = pending_update.take().expect("pending update exists");
            config.personal_qq.component_version = update.candidate_version.clone();
            save_config(data_dir, config)?;
            personal_qq::write_component_version(
                &control_dir,
                &config.personal_qq.component_version,
            )?;
            personal_qq::write_status(
                &control_dir,
                "login_required",
                &format!(
                    "NapCat {} 已通过启动验证；如尚未登录，请在网页扫描二维码",
                    update.candidate_version
                ),
            )?;
        }

        let should_start = !runtime.connector_is_running()
            && !attempted
            && (config.personal_qq.enabled || requested);
        if should_start {
            attempted = true;
            if env::var_os("DICE_PORTABLE_SKIP_QQ").is_some() {
                personal_qq::write_status(
                    &control_dir,
                    "disabled",
                    "当前启动已通过 DICE_PORTABLE_SKIP_QQ 禁用个人 QQ 组件",
                )?;
                personal_qq::consume_request(&control_dir)?;
            } else {
                let preferred_version = rollback_version
                    .as_deref()
                    .unwrap_or(&config.personal_qq.component_version);
                let allow_update = rollback_version.is_none();
                let force_fresh_qrcode = matches!(
                    request_action,
                    Some(personal_qq::PersonalQqRequestAction::Switch)
                );
                match personal_qq::start(
                    data_dir,
                    config.web_port,
                    &config.onebot_token,
                    Some(preferred_version),
                    allow_update,
                    force_fresh_qrcode,
                ) {
                    Ok(personal_qq::StartResult::Started(child)) => {
                        let component_version = child.component_version.clone();
                        runtime.attach_connector(child)?;
                        config.personal_qq.enabled = true;
                        config.personal_qq.risk_acknowledged = true;
                        pending_update = PendingPersonalQqUpdate::new(
                            &config.personal_qq.component_version,
                            &component_version,
                            Instant::now(),
                        );
                        if pending_update.is_none() {
                            personal_qq::write_component_version(&control_dir, &component_version)?;
                        }
                        save_config(data_dir, config)?;
                        rollback_version = None;
                        personal_qq::consume_request(&control_dir)?;
                    }
                    Ok(personal_qq::StartResult::MissingQq) => {
                        personal_qq::consume_request(&control_dir)?;
                    }
                    Err(error) => {
                        personal_qq::write_status(
                            &control_dir,
                            "failed",
                            &format!("个人 QQ 组件启动失败：{error}"),
                        )?;
                        personal_qq::consume_request(&control_dir)?;
                    }
                }
            }
        }
        thread::sleep(Duration::from_millis(500));
    }
    Ok(())
}

#[cfg(target_os = "windows")]
fn open_browser(url: &str) {
    let _ = Command::new("cmd")
        .args(["/C", "start", "", url])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
}

#[cfg(target_os = "windows")]
struct ProcessJob(windows_sys::Win32::Foundation::HANDLE);

#[cfg(target_os = "windows")]
impl ProcessJob {
    fn new() -> Result<Self, String> {
        use std::{mem::size_of, ptr};
        use windows_sys::Win32::System::JobObjects::{
            CreateJobObjectW, JobObjectExtendedLimitInformation, SetInformationJobObject,
            JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        };

        let handle = unsafe { CreateJobObjectW(ptr::null(), ptr::null()) };
        if handle.is_null() {
            return Err(format!(
                "cannot create the Windows process job: {}",
                io::Error::last_os_error()
            ));
        }
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        let configured = unsafe {
            SetInformationJobObject(
                handle,
                JobObjectExtendedLimitInformation,
                (&raw const limits).cast(),
                size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            )
        };
        if configured == 0 {
            unsafe {
                windows_sys::Win32::Foundation::CloseHandle(handle);
            }
            return Err(format!(
                "cannot configure the Windows process job: {}",
                io::Error::last_os_error()
            ));
        }
        Ok(Self(handle))
    }

    fn assign(&self, child: &mut Child) -> Result<(), String> {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::System::JobObjects::AssignProcessToJobObject;

        let assigned = unsafe { AssignProcessToJobObject(self.0, child.as_raw_handle().cast()) };
        if assigned == 0 {
            let error = io::Error::last_os_error();
            let _ = child.kill();
            let _ = child.wait();
            return Err(format!(
                "cannot attach a child process to the Windows process job: {error}"
            ));
        }
        Ok(())
    }
}

#[cfg(target_os = "windows")]
impl Drop for ProcessJob {
    fn drop(&mut self) {
        unsafe {
            windows_sys::Win32::Foundation::CloseHandle(self.0);
        }
    }
}

#[cfg(target_os = "windows")]
struct PortableRuntime {
    root: PathBuf,
    data_dir: PathBuf,
    job: ProcessJob,
    connector_job: Option<ProcessJob>,
    connector: Option<Child>,
    connector_qrcode_watcher: Option<personal_qq::QrcodeWatcher>,
    connector_start_gate: Option<PathBuf>,
    postgres: Option<Child>,
    postgres_managed: bool,
    server: Option<Child>,
    shutdown_complete: bool,
}

#[cfg(target_os = "windows")]
impl PortableRuntime {
    fn new(root: &Path, data_dir: &Path) -> Result<Self, String> {
        Ok(Self {
            root: root.to_path_buf(),
            data_dir: data_dir.to_path_buf(),
            job: ProcessJob::new()?,
            connector_job: None,
            connector: None,
            connector_qrcode_watcher: None,
            connector_start_gate: None,
            postgres: None,
            postgres_managed: false,
            server: None,
            shutdown_complete: false,
        })
    }

    fn attach_postgres(&mut self, mut child: Child) -> Result<(), String> {
        self.job.assign(&mut child)?;
        self.postgres = Some(child);
        self.postgres_managed = true;
        Ok(())
    }

    fn manage_existing_postgres(&mut self) {
        self.postgres_managed = true;
    }

    fn attach_server(&mut self, mut child: Child) -> Result<(), String> {
        self.job.assign(&mut child)?;
        self.server = Some(child);
        Ok(())
    }

    fn attach_connector(
        &mut self,
        mut connector: personal_qq::ManagedPersonalQq,
    ) -> Result<(), String> {
        let job = ProcessJob::new()?;
        job.assign(&mut connector.child)?;
        if let Err(error) = fs::write(&connector.start_gate, b"start") {
            drop(job);
            let _ = connector.child.wait();
            let _ = fs::remove_file(&connector.start_gate);
            return Err(format!(
                "cannot release the managed QQ process start gate: {error}"
            ));
        }
        self.connector_job = Some(job);
        self.connector = Some(connector.child);
        self.connector_qrcode_watcher = Some(connector.qrcode_watcher);
        self.connector_start_gate = Some(connector.start_gate);
        Ok(())
    }

    fn connector_is_running(&self) -> bool {
        self.connector.is_some()
    }

    fn poll_connector(&mut self) -> Result<Option<String>, String> {
        let Some(connector) = self.connector.as_mut() else {
            return Ok(None);
        };
        let Some(status) = connector.try_wait().map_err(display)? else {
            return Ok(None);
        };
        self.connector_qrcode_watcher.take();
        self.connector.take();
        self.connector_job.take();
        self.clear_connector_start_gate();
        if let Err(error) = personal_qq::clear_qrcode(&self.data_dir) {
            eprintln!("QQ login QR cleanup warning: {error}");
        }
        Ok(Some(status.to_string()))
    }

    fn stop_connector(&mut self) -> Result<(), String> {
        self.connector_qrcode_watcher.take();
        self.connector_job.take();
        if let Some(mut connector) = self.connector.take() {
            connector.wait().map_err(display)?;
        }
        self.clear_connector_start_gate();
        if let Err(error) = personal_qq::clear_qrcode(&self.data_dir) {
            eprintln!("QQ login QR cleanup warning: {error}");
        }
        Ok(())
    }

    fn clear_connector_start_gate(&mut self) {
        if let Some(path) = self.connector_start_gate.take() {
            match fs::remove_file(path) {
                Ok(()) => {}
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => eprintln!("QQ process start-gate cleanup warning: {error}"),
            }
        }
    }

    fn shutdown(&mut self) -> Result<(), String> {
        self.shutdown_inner()
    }

    fn shutdown_inner(&mut self) -> Result<(), String> {
        if self.shutdown_complete {
            return Ok(());
        }

        if self.connector.is_some()
            || self.connector_job.is_some()
            || self.connector_qrcode_watcher.is_some()
            || self.connector_start_gate.is_some()
        {
            let _ = personal_qq::write_status(
                &personal_qq::control_dir(&self.data_dir),
                "stopping",
                "正在停止个人 QQ 组件",
            );
            self.stop_connector()?;
            let _ = personal_qq::write_status(
                &personal_qq::control_dir(&self.data_dir),
                "stopped",
                "个人 QQ 组件已停止",
            );
        }

        if let Some(mut server) = self.server.take() {
            if server.try_wait().map_err(display)?.is_none() {
                let _ = server.kill();
            }
            server.wait().map_err(display)?;
        }

        if self.postgres_managed {
            let (_, pg_ctl, _, _) = postgres_paths(&self.root);
            let status = Command::new(pg_ctl)
                .arg("stop")
                .arg("-D")
                .arg(self.data_dir.join("postgresql"))
                .arg("-m")
                .arg("fast")
                .arg("-t")
                .arg("60")
                .arg("-w")
                .status()
                .map_err(display)?;
            if !status.success() {
                if let Some(postgres) = self.postgres.as_mut() {
                    let _ = postgres.kill();
                    let _ = postgres.wait();
                }
                return Err("portable PostgreSQL did not stop cleanly".into());
            }
            if let Some(mut postgres) = self.postgres.take() {
                postgres.wait().map_err(display)?;
            }
            self.postgres_managed = false;
        }

        self.shutdown_complete = true;
        Ok(())
    }
}

#[cfg(target_os = "windows")]
impl Drop for PortableRuntime {
    fn drop(&mut self) {
        if let Err(error) = self.shutdown_inner() {
            eprintln!("Portable runtime cleanup warning: {error}");
        }
    }
}

fn display(error: impl std::fmt::Display) -> String {
    error.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temporary_directory(name: &str) -> PathBuf {
        let path =
            env::temp_dir().join(format!("dice-keeper-launcher-{name}-{}", random_urlsafe(8)));
        fs::create_dir_all(&path).expect("create temporary directory");
        path
    }

    #[test]
    fn config_backup_recovers_corrupt_primary() {
        let data_dir = temporary_directory("config-recovery");
        let mut config = load_or_create_config(&data_dir).expect("create config");
        save_config(&data_dir, &config).expect("save first config");
        config.web_port = 8089;
        save_config(&data_dir, &config).expect("save second config");
        fs::write(data_dir.join("portable-config.json"), b"not json")
            .expect("corrupt primary config");

        let recovered = load_or_create_config(&data_dir).expect("recover backup");
        assert_eq!(recovered.web_port, 8080);
        assert!(read_config(&data_dir.join("portable-config.json"))
            .expect("read restored primary")
            .is_some());

        fs::remove_dir_all(data_dir).expect("remove temporary directory");
    }

    #[test]
    fn occupied_port_is_not_reused() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind occupied port");
        let occupied = listener.local_addr().expect("local address").port();
        let fallback = if occupied < u16::MAX {
            occupied + 1
        } else {
            occupied - 1
        };

        let selected = choose_port(occupied, fallback..=fallback).expect("select fallback port");
        assert_eq!(selected, fallback);
    }

    #[test]
    fn interrupted_first_save_is_recovered() {
        let data_dir = temporary_directory("interrupted-save");
        let config = load_or_create_config(&data_dir).expect("create config");
        let serialized = serde_json::to_vec_pretty(&config).expect("serialize config");
        fs::write(data_dir.join("portable-config.new.json"), serialized)
            .expect("write interrupted save");

        let recovered = load_or_create_config(&data_dir).expect("recover interrupted save");
        assert_eq!(recovered.master_key, config.master_key);
        assert!(data_dir.join("portable-config.json").exists());
        assert!(!data_dir.join("portable-config.new.json").exists());

        fs::remove_dir_all(data_dir).expect("remove temporary directory");
    }

    #[test]
    fn legacy_config_is_migrated_without_rotating_secrets() {
        let data_dir = temporary_directory("legacy-config");
        let legacy = serde_json::json!({
            "database_password":"database-secret",
            "session_secret":"session-secret",
            "master_key":"master-key",
            "onebot_token":"onebot-secret",
            "web_port":8087,
            "postgres_port":55439
        });
        fs::write(
            data_dir.join("portable-config.json"),
            serde_json::to_vec_pretty(&legacy).expect("serialize legacy config"),
        )
        .expect("write legacy config");

        let migrated = load_or_create_config(&data_dir).expect("migrate legacy config");
        assert_eq!(migrated.schema_version, PORTABLE_CONFIG_SCHEMA_VERSION);
        assert_eq!(migrated.database_password, "database-secret");
        assert_eq!(migrated.onebot_token, "onebot-secret");
        assert!(!migrated.personal_qq.enabled);
        assert_eq!(
            migrated.personal_qq.component_version,
            personal_qq::COMPONENT_VERSION
        );

        fs::remove_dir_all(data_dir).expect("remove temporary directory");
    }

    #[test]
    fn changed_qq_component_waits_for_validation_and_retains_rollback_target() {
        let started_at = Instant::now();
        let pending = PendingPersonalQqUpdate::new("v4.18.13", "v4.19.2", started_at)
            .expect("changed version creates pending validation");

        assert_eq!(pending.previous_version, "v4.18.13");
        assert_eq!(pending.candidate_version, "v4.19.2");
        assert!(!pending.validation_complete(
            started_at + PERSONAL_QQ_UPDATE_VALIDATION_PERIOD - Duration::from_millis(1)
        ));
        assert!(pending.validation_complete(started_at + PERSONAL_QQ_UPDATE_VALIDATION_PERIOD));
        assert!(PendingPersonalQqUpdate::new("v4.18.13", "v4.18.13", started_at).is_none());
    }
}
