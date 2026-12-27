package tools.oracle;

import ij.IJ;
import ij.ImagePlus;
import ij.WindowManager;
import ij.measure.ResultsTable;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.IdentityHashMap;
import ij.ImageJ;
import ij.macro.Interpreter;

/**
 * Protocol runner for ImageJ oracle macros.
 *
 * Replaces direct ij.ImageJ -eval invocation which unconditionally exited with status 0
 * even when macros were aborted via exit(...) or runtime errors.
 *
 * Protocol contract:
 * - Macro executes cleanly without abortion -> exits with code 0; macro return value (if any) printed to stdout.
 * - Ordinary stdout containing "[aborted]" (e.g. from print("[aborted]")) is preserved and exits with code 0.
 * - Macro aborts or throws an uncaught error -> logs [oracle-macro-aborted] to stderr and exits with code 1.
 * - Non-eval invocations (e.g. doctor, file opens) delegate directly to ImageJ.main.
 */
public class OracleRunner {
    public static final String ABORT_MARKER = "[oracle-macro-aborted]";

    private static void restoreState(ImagePlus image, Path path) throws Exception {
        String[] fields = Files.readString(path).split(" ");
        image.setDimensions(Integer.parseInt(fields[0]), Integer.parseInt(fields[1]), Integer.parseInt(fields[2]));
        image.setPosition(Integer.parseInt(fields[3]), Integer.parseInt(fields[4]), Integer.parseInt(fields[5]));
        // ImagePlus.setSlice can change the linear index independently of C/Z/T.
        image.setSlice(Integer.parseInt(fields[6]));
        if (fields.length == 9)
            image.getProcessor().setThreshold(Double.parseDouble(fields[7]), Double.parseDouble(fields[8]),
                    ij.process.ImageProcessor.RED_LUT);
        else
            image.getProcessor().resetThreshold();
    }

    private static void saveState(ImagePlus image, Path path) throws Exception {
        ij.process.ImageProcessor ip = image.getProcessor();
        String state = image.getNChannels() + " " + image.getNSlices() + " " + image.getNFrames()
                + " " + image.getC() + " " + image.getZ() + " " + image.getT() + " " + image.getCurrentSlice();
        if (ip.getMinThreshold() != ij.process.ImageProcessor.NO_THRESHOLD)
            state += " " + ip.getMinThreshold() + " " + ip.getMaxThreshold();
        Files.writeString(path, state);
    }

    private static void runBatch(String[] args) throws Exception {
        Path dir = Path.of(args[1]);
        IdentityHashMap<ImagePlus, String> origins = new IdentityHashMap<>();
        ImagePlus active = null;
        Interpreter.batchMode = true;
        for (int i = 3; i < args.length; i++) {
            String prefix = "in-" + args[i];
            ImagePlus image = IJ.openImage(dir.resolve(prefix + ".tif").toString());
            if (image == null) throw new IllegalArgumentException("Cannot open input");
            image.setTitle(Files.readString(dir.resolve(prefix + ".title")));
            restoreState(image, dir.resolve(prefix + ".state"));
            origins.put(image, args[i]);
            Interpreter.addBatchModeImage(image);
            if (args[i].equals(args[2])) active = image;
        }
        if (active != null) {
            Interpreter.activateImage(active);
            WindowManager.setTempCurrentImage(active);
        }
        Interpreter interpreter = new Interpreter();
        String value = interpreter.run(Files.readString(dir.resolve("source.ijm")),
                Files.readString(dir.resolve("argument")));
        if (interpreter.wasError()) throw new RuntimeException(interpreter.getErrorMessage());
        Files.writeString(dir.resolve("return"), value == null ? "" : value);
        ResultsTable table = ResultsTable.getResultsTable();
        try (java.io.BufferedWriter rows = Files.newBufferedWriter(dir.resolve("results.tsv"))) {
            if (table.size() > 0) {
                rows.write(table.getColumnHeadings() + "\n");
                for (int i = 0; i < table.size(); i++) rows.write(table.getRowAsString(i) + "\n");
            }
        }
        active = WindowManager.getCurrentImage();
        int[] ids = Interpreter.getBatchModeImageIDs();
        StringBuilder manifest = new StringBuilder();
        for (int i = 0; i < ids.length; i++) {
            ImagePlus image = Interpreter.getBatchModeImage(ids[i]);
            saveState(image, dir.resolve("out-" + i + ".state"));
            manifest.append(origins.getOrDefault(image, "-")).append(image == active ? " 1\n" : " 0\n");
            Files.writeString(dir.resolve("out-" + i + ".title"), image.getTitle());
            // Duplicator.java:102 marks titles for WindowManager, outside pixel metadata.
            String unique = image.getProp("UniqueName");
            if (unique != null) {
                Files.writeString(dir.resolve("out-" + i + ".unique"), unique);
                image.setProp("UniqueName", (String)null);
            }
            if (!IJ.saveAsTiff(image, dir.resolve("out-" + i + ".tif").toString()))
                throw new IllegalStateException("Cannot save window");
        }
        Files.writeString(dir.resolve("windows"), manifest);
    }

    public static void main(String[] args) {
        if (args.length >= 3 && "--trusted-batch".equals(args[0])) {
            try {
                runBatch(args);
                System.exit(0);
            } catch (Throwable t) {
                System.err.println(ABORT_MARKER + " " + t);
                System.exit(1);
            }
            return;
        }
        if (args.length == 3 && "--trusted-image".equals(args[0])) {
            try {
                java.nio.file.Path dir = java.nio.file.Paths.get(args[1]);
                ij.ImagePlus input = IJ.openImage(dir.resolve("input.tif").toString());
                if (input == null) throw new IllegalArgumentException("Cannot open input");
                restoreState(input, dir.resolve("input.state"));
                input.setTitle(args[2]);
                Interpreter.batchMode = true;
                Interpreter.addBatchModeImage(input);
                ij.WindowManager.setTempCurrentImage(input);
                Interpreter interpreter = new Interpreter();
                String value = interpreter.run(java.nio.file.Files.readString(dir.resolve("source.ijm")), "");
                if (interpreter.wasError()) throw new RuntimeException(interpreter.getErrorMessage());
                ij.ImagePlus result = ij.WindowManager.getCurrentImage();
                if (result != null) saveState(result, dir.resolve("output.state"));
                if (result != null && !IJ.saveAsTiff(result, dir.resolve("output.tif").toString()))
                    throw new IllegalStateException("Cannot save output");
                if (value != null) System.out.print(value);
                System.exit(0);
            } catch (Throwable t) {
                System.err.println(ABORT_MARKER + " " + t);
                System.exit(1);
            }
            return;
        }
        int evalIdx = -1;
        for (int i = 0; i < args.length; i++) {
            if ("-eval".equals(args[i]) && i + 1 < args.length) {
                evalIdx = i;
                break;
            }
        }

        if (evalIdx >= 0) {
            String macro = args[evalIdx + 1];
            Interpreter.batchMode = true;
            try {
                Interpreter interpreter = new Interpreter();
                String rtn = interpreter.run(macro, "");
                if (interpreter.wasError() || "[aborted]".equals(rtn)) {
                    System.err.println(ABORT_MARKER);
                    System.exit(1);
                }
                if (rtn != null) {
                    System.out.print(rtn);
                }
                System.exit(0);
            } catch (Throwable t) {
                System.err.println(ABORT_MARKER + " Exception: " + t.getMessage());
                t.printStackTrace(System.err);
                System.exit(1);
            }
        } else {
            ImageJ.main(args);
        }
    }
}
