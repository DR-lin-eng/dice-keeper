fn main() {
    // Track the directory so adding a new migration invalidates cached sqlx::migrate! output.
    println!("cargo:rerun-if-changed=../../migrations");
}
