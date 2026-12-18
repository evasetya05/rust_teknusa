cd ~/app/rust/rust_teknusa

scp target/release/erp_rust eva@100.100.50.74:/tmp/erp_rust.new




sudo systemctl stop erp-rust

sudo cp erp_rust erp_rust.backup.$(date +%Y%m%d_%H%M%S)

sudo install -o eva -g eva -m 755 /tmp/erp_rust.new /srv/apps/rust_teknusa/erp_rust

sudo systemctl start erp-rust
