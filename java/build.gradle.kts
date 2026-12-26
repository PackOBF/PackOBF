plugins {
    id("java")
    id("com.vanniktech.maven.publish") version "0.37.0"
}

group = "me.misieur"
version = "1.0.0-beta.3" // x-release-please-version

java {
    toolchain {
        languageVersion = JavaLanguageVersion.of(21)
    }
}

tasks.withType<JavaCompile>().configureEach {
    options.release.set(8)
}

mavenPublishing {
    publishToMavenCentral()

    signAllPublications()

    coordinates(group.toString(), "packobf", version.toString())

    pom {
        name = "PackOBF"
        description = "An open-source Minecraft: Java Edition resource pack minimizer written in Rust."
        inceptionYear = "2026"
        url = "https://github.com/PackOBF/PackOBF/"
        licenses {
            license {
                name = "The MIT License"
                url = "https://github.com/PackOBF/PackOBF/blob/main/LICENSE.md"
                distribution = "repo"
            }
        }
        developers {
            developer {
                id = "misieur"
                name = "Misieur"
                url = "https://github.com/misieur/"
            }
        }
        scm {
            url = "https://github.com/PackOBF/PackOBF/"
            connection = "scm:git:git://github.com/PackOBF/PackOBF.git"
            developerConnection = "scm:git:ssh://git@github.com/PackOBF/PackOBF.git"
        }
    }
}


val nativeDir = layout.buildDirectory.dir("external-natives")

tasks.processResources {
    from(nativeDir) {
        into("packobf-natives")
    }
    from("../LICENSE.md")
}
