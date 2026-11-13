use std::fs;
use std::net::{TcpListener, UdpSocket};
use std::os::unix::net::UnixListener;
use std::thread;
use std::time::Duration;

const NUM_THREADS: usize = 4;

fn worker_thread(id: usize) {
    println!("Thread {id} started");
    for i in 0..1_000_000 {
        let _ = i * i;
        if i % 10_000 == 0 {
            thread::sleep(Duration::from_millis(100));
        }
    }
    println!("Thread {id} finished");
}

fn main() {
    println!("Multi-threaded test application with sockets");
    println!("Main PID: {}", std::process::id());

    // TCP socket
    let tcp_listener = TcpListener::bind("127.0.0.1:12345").ok();
    if let Some(ref listener) = tcp_listener {
        // Get FD via as_raw_fd for display
        #[cfg(unix)]
        {
            use std::os::unix::io::AsRawFd;
            println!("TCP socket listening on 127.0.0.1:12345 (fd={})", listener.as_raw_fd());
        }
        #[cfg(not(unix))]
        println!("TCP socket listening on 127.0.0.1:12345");
    } else {
        eprintln!("TCP bind failed");
    }

    // UDP socket
    let udp_socket = UdpSocket::bind("127.0.0.1:12346").ok();
    if let Some(ref socket) = udp_socket {
        #[cfg(unix)]
        {
            use std::os::unix::io::AsRawFd;
            println!("UDP socket bound to 127.0.0.1:12346 (fd={})", socket.as_raw_fd());
        }
        #[cfg(not(unix))]
        println!("UDP socket bound to 127.0.0.1:12346");
    } else {
        eprintln!("UDP bind failed");
    }

    // Unix socket
    let unix_path = format!("/tmp/test_multithread_{}.sock", std::process::id());
    let _ = fs::remove_file(&unix_path);
    let unix_listener = UnixListener::bind(&unix_path).ok();
    if let Some(ref listener) = unix_listener {
        #[cfg(unix)]
        {
            use std::os::unix::io::AsRawFd;
            println!("Unix socket listening at {} (fd={})", unix_path, listener.as_raw_fd());
        }
        #[cfg(not(unix))]
        println!("Unix socket listening at {unix_path}");
    } else {
        eprintln!("Unix socket bind failed");
    }

    println!(
        "
Creating {NUM_THREADS} threads...
"
    );

    let handles: Vec<_> =
        (0..NUM_THREADS).map(|i| thread::spawn(move || worker_thread(i))).collect();

    for h in handles {
        h.join().unwrap();
    }

    println!(
        "
All threads completed"
    );
    println!("Total threads (main + workers): {}", NUM_THREADS + 1);

    // Cleanup
    if tcp_listener.is_some() {
        println!("Closed TCP socket");
    }
    if udp_socket.is_some() {
        println!("Closed UDP socket");
    }
    if let Some(_) = unix_listener {
        let _ = fs::remove_file(&unix_path);
        println!("Closed Unix socket");
    }
}
