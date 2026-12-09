
import os,sys; sys.path.insert(0,os.path.dirname(__file__))
import discover_datasets, download_datasets, normalize_datasets, deduplicate, generate_synthetic, validate_labels, balance_dataset, export_laya, export_qwen, validate_dataset
def main():
 discover_datasets.main(); download_datasets.main(); normalize_datasets.main(); deduplicate.main(); generate_synthetic.main(); validate_labels.main(); balance_dataset.main(); export_laya.main(); export_qwen.main(); validate_dataset.main(); print("BUILD OK")
if __name__=="__main__": main()
