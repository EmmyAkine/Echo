//! Phone receive-path tests.
//!
//! The test module is separate from production code so the transport
//! implementation remains easy to scan.

    use super::*;

    #[test]
    fn incoming_path_avoids_existing_file_and_temp_file() {
        let directory =
            std::env::temp_dir().join(format!("echo-phone-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&directory).unwrap();
        std::fs::write(directory.join("photo.jpg"), b"existing").unwrap();
        std::fs::write(directory.join("photo (1).echo-part"), b"partial").unwrap();

        assert_eq!(
            collision_free_path(&directory, "photo.jpg"),
            directory.join("photo (2).jpg")
        );
        let _ = std::fs::remove_dir_all(directory);
    }



