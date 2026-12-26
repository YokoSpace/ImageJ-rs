package fixtures;

import ij.process.ImageProcessor;
import java.nio.file.Files;
import java.nio.file.Paths;

public class PausedMaskFilter extends RectInvertFilter {
    public void run(ImageProcessor ip) {
        super.run(ip);
        try {
            Files.createFile(Paths.get("mutated"));
            Thread.sleep(30000);
        } catch (Exception e) {
            throw new IllegalStateException(e);
        }
    }
}
